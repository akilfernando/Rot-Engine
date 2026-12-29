//! Call Script Function: an action that calls a function a Lua script on an
//! object offers with `functions = { ... }`, through `Script:call`. The
//! generated Lua guards the call, so a missing script or function, or an
//! error in it, warns once and the rest of the event goes on.
use super::{at, lua_string, name, pad, Arg, Compiler, Expr, FieldKind, Node, Result, Scope};
use super::{Ty, VariableType, TARGET};
use std::fmt::Write as _;

/// At most this many arguments in one call.
pub const MAX_CALL_ARGS: usize = 8;

/// The variable types a call's result can go to.
pub const CALL_RESULTS: &[VariableType] = &[
    VariableType::Number,
    VariableType::Boolean,
    VariableType::Text,
    VariableType::Vector,
    VariableType::Object,
];

pub(super) const SPEC: super::Spec = super::Spec {
    name: "call_script_function",
    title: "Call Script Function",
    about: "Calls a function a Lua script on the target offers in its `functions` table, then goes on.",
    fields: &[
        TARGET,
        super::req(
            "function",
            "Function",
            FieldKind::ScriptFunction,
            "Name of the function, 1 to 128 bytes, exact and case-sensitive.",
        ),
        super::opt(
            "args",
            "Arguments",
            FieldKind::Values,
            "List of at most 8 values: numbers, Booleans, text, vectors or object variables. The function receives them after `properties` and `host`.",
        ),
        super::opt(
            "result",
            "Result",
            FieldKind::Variable(CALL_RESULTS),
            "Variable to keep the function's first result in: a number, Boolean, text, vector or object variable.",
        ),
    ],
    example: r#"{ "do": "call_script_function", "target": "door", "function": "take_damage", "args": [10], "result": "count" }"#,
};

/// Lua that finds the script and calls it, giving `true` and the first
/// result, or `false` after one warning per action and script instance. The
/// name reaches Lua only as an escaped string. A limit passes through
/// `pcall` and still fails the tick.
pub(super) const CALL_HELPER: &str = "\
local function call_function(host, object, name, place, ...)
    local problem
    if object and object.id ~= nil then
        local script, missing = object:script_with_function(name)
        if script then
            local ok, value = pcall(script.call, script, name, ...)
            if ok then
                return true, value
            end
            problem = string.gsub(value, \"^[^\\n]-%.vscript:%d+: \", \"\")
        else
            problem = missing
        end
    else
        problem = \"the target is not set or was destroyed\"
    end
    warn_once(host, place, place .. \": \" .. problem)
    return false
end
";

/// Lua that keeps a call's result when the variable can hold it exactly, and
/// otherwise warns once and leaves the variable.
pub(super) const RESULT_HELPER: &str = "\
local result_names = { [\"nil\"] = \"nothing\", boolean = \"a Boolean\", number = \"a number\", string = \"text\", table = \"a table\", userdata = \"an object\", vector = \"a vector of three numbers\" }
local function exact(value)
    return type(value) == \"number\" and value + 0.0 == value
end
local function call_result(host, v, name, kind, place, ok, value)
    if not ok then
        return
    end
    local found = type(value)
    if kind == \"number\" and exact(value) then
        v[name] = value + 0.0
        return
    elseif kind == \"vector\" and found == \"table\" then
        local count = 0
        for _ in pairs(value) do
            count = count + 1
        end
        if count == 3 and exact(value[1]) and exact(value[2]) and exact(value[3]) then
            v[name] = { value[1] + 0.0, value[2] + 0.0, value[3] + 0.0 }
            return
        end
    elseif kind ~= \"number\" and found == kind or kind == \"userdata\" and value == nil then
        v[name] = value
        return
    end
    local got = found == kind and \"a number too large to keep exactly\" or result_names[found]
    warn_once(host, place, place .. \": the result is \" .. got .. \", not \" .. result_names[kind] .. \"; \" .. name .. \" is unchanged\")
end
";

/// The reference text about the action, after the Actions table.
pub(super) const REFERENCE: &str = "\n\
     `call_script_function` calls a function another script offers, as `Script:call` does in \
     Lua. Only Lua scripts offer functions: `return { functions = { take_damage = \
     function(properties, host, amount) ... end } }`. On an object with several scripts, the \
     first enabled one that offers the function runs, in component order. The function runs at \
     once, as its own script, and its changes stay in the tick; the call goes nowhere over the \
     network. When the call cannot be made, the Console shows one warning for that action and \
     script, such as `On Click › Call Script Function (events[0].actions[0]): no script on \
     \"Door\" offers a function \"take_damage\"`, and the event goes on with the next action. \
     That covers an unset or destroyed target, a missing or disabled script, a missing \
     function, an error in the function, an argument that is not finite or is text over 4096 \
     bytes, and calls more than 8 deep. An instruction, time or memory limit still stops the \
     game. The function cannot wait: `host.wait` in it is such an error, but it can start a \
     coroutine. An object the function destroys is gone from the next tick.\n\n\
     `result` keeps only what the variable holds exactly: a number, Boolean, text, a table of \
     exactly three numbers for a vector, or an object. No result clears an object variable. \
     Anything else warns once and leaves the variable as it was.\n";

impl Compiler {
    /// One line of Lua, so the action has one line to stop on.
    pub(super) fn call_script_function(
        &self,
        out: &mut String,
        path: &str,
        node: &Node,
        scope: Scope,
        handle: &str,
        depth: usize,
    ) -> Result<()> {
        let function = name(&format!("{path}.function"), node.name("function"))?;
        let place = lua_string(&format!("{} › {} ({path})", self.event, node.spec.title));
        let mut call = format!(
            "call_function(host, {handle}, {}, {place}",
            lua_string(function)
        );
        let args = match node.arg("args") {
            Some(Arg::Values(args)) => args.as_slice(),
            _ => &[],
        };
        if args.len() > MAX_CALL_ARGS {
            return Err(at(
                &format!("{path}.args[{MAX_CALL_ARGS}]"),
                format!("a call has at most {MAX_CALL_ARGS} arguments"),
            ));
        }
        for (index, arg) in args.iter().enumerate() {
            let path = format!("{path}.args[{index}]");
            finite(&path, arg)?;
            let (code, ty) = self.value(&path, arg, depth)?;
            if matches!(ty, Ty::Sound | Ty::Prefab) {
                return Err(at(
                    &path,
                    format!("{} cannot be passed to a script function", ty.name()),
                ));
            }
            let _ = write!(call, ", {code}");
        }
        call.push(')');
        self.warns.set(true);
        self.calls.set(true);
        let i = pad(scope.indent);
        if node.arg("result").is_none() {
            let _ = writeln!(out, "{i}{call}");
            return Ok(());
        }
        let result_path = format!("{path}.result");
        let (result, ty) = self.var(&result_path, node.name("result"))?;
        let kind = match ty {
            Ty::Number => "number",
            Ty::Bool => "boolean",
            Ty::Text => "string",
            Ty::Vector => "vector",
            Ty::Object => "userdata",
            Ty::Sound | Ty::Prefab => {
                return Err(at(
                    &result_path,
                    format!("{result:?} is {}; a result cannot be one", ty.name()),
                ))
            }
        };
        self.results.set(true);
        let _ = writeln!(
            out,
            "{i}call_result(host, v, {}, \"{kind}\", {place}, {call})",
            lua_string(&result)
        );
        Ok(())
    }
}

/// A number written in an argument that Lua source cannot spell.
fn finite(path: &str, value: &Expr) -> Result<()> {
    match value {
        Expr::Number(number) if !number.is_finite() => Err(at(path, "a number must be finite")),
        Expr::Vector(items) => items
            .iter()
            .enumerate()
            .try_for_each(|(index, item)| finite(&format!("{path}[{index}]"), item)),
        Expr::Calc(calc) => calc
            .args
            .iter()
            .enumerate()
            .try_for_each(|(index, item)| finite(&format!("{path}.args[{index}]"), item)),
        _ => Ok(()),
    }
}

/// `args` as the file writes it.
pub(super) fn parse_values(
    path: &str,
    value: &serde_json::Value,
    depth: usize,
) -> Result<Vec<Expr>> {
    super::array(path, value)?
        .iter()
        .enumerate()
        .map(|(index, value)| super::parse_expr(&format!("{path}[{index}]"), value, depth + 1))
        .collect()
}

pub(super) fn write_values(out: &mut String, values: &[Expr]) {
    out.push('[');
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        super::write_expr(out, value);
    }
    out.push(']');
}
