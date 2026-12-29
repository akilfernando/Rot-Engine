//! Lua completion files: a `.luarc.json` and an annotations file at the
//! project root that let a Lua language server in the creator's code editor
//! complete and check the engine's API.
//!
//! The annotations are generated when written, from the signature rows of
//! `docs/LUA-API.md` (built into the editor) and the globals of a real
//! Script environment. A test in `rot-behavior` keeps every registered
//! host function and handle method documented in those rows, and the tests
//! here keep every row and every sandbox global in the annotations, so the
//! files cannot drift from the API.
//!
//! The editor writes them only when asked. It replaces a file it wrote (it
//! marks both) and asks before replacing one it did not. Builds and asset
//! packages never include them: Build copies what scenes use, and packages
//! hold folders inside `Assets`.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

const REFERENCE: &str = include_str!("../../../../docs/LUA-API.md");

/// The annotations file, at the project root beside `.luarc.json`.
pub(in crate::scene_editor) const ANNOTATIONS_FILE: &str = "rot-lua-api.lua";
pub(in crate::scene_editor) const LUARC_FILE: &str = ".luarc.json";
/// The hidden MCP operation, through `rot_tools`.
pub(super) const OPERATION: &str = "project_lua_completion_write";
/// The first line of the annotations file the editor writes.
pub(in crate::scene_editor) const ANNOTATIONS_MARK: &str = "---@meta rot-lua-api";
/// The key that marks a `.luarc.json` the editor wrote.
pub(in crate::scene_editor) const LUARC_MARK: &str = "rot.generated";

/// One signature row of the Lua reference.
#[derive(Debug, PartialEq)]
struct Entry {
    /// The annotation class it belongs to, such as `RotHost` or `Object`.
    class: String,
    name: String,
    kind: Kind,
    description: String,
}

#[derive(Debug, PartialEq)]
enum Kind {
    Field,
    Function(Vec<Param>),
    Method(Vec<Param>),
    Callback(Vec<Param>),
}

#[derive(Debug, PartialEq)]
struct Param {
    name: String,
    optional: bool,
}

/// The class a dotted host path belongs to: `host` is `RotHost`,
/// `host.ui` is `RotHostUi`.
fn host_class(path: &str) -> String {
    path.split('.')
        .map(|part| {
            part.split('_')
                .map(|word| {
                    let mut chars = word.chars();
                    chars.next().map_or(String::new(), |first| {
                        first.to_uppercase().chain(chars).collect()
                    })
                })
                .collect::<String>()
        })
        .fold(String::from("Rot"), |class, part| class + &part)
}

fn identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// `origin, direction [, options]`, `volume?` and `...` as parameters.
/// Everything after an opening bracket is optional, as Lua's optional
/// arguments are trailing.
fn params(list: &str) -> Vec<Param> {
    let mut pieces = Vec::new();
    let mut depth = 0;
    let mut current = String::new();
    let mut optional = false;
    let mut piece_optional = false;
    for ch in list.chars() {
        match ch {
            '{' | '(' => {
                depth += 1;
                current.push(ch);
            }
            '}' | ')' => {
                depth -= 1;
                current.push(ch);
            }
            '[' if depth == 0 => {
                optional = true;
                piece_optional |= current.trim().is_empty();
            }
            ']' if depth == 0 => {}
            ',' if depth == 0 => {
                pieces.push((std::mem::take(&mut current), piece_optional));
                piece_optional = optional;
            }
            _ => current.push(ch),
        }
    }
    pieces.push((current, piece_optional));
    let mut params = Vec::new();
    for (text, optional) in pieces {
        let text = text.trim();
        let questioned = text.ends_with('?');
        let text = text.trim_end_matches('?');
        if text.is_empty() {
            continue;
        }
        let name = if text == "..." || identifier(text) {
            text.to_owned()
        } else {
            format!("arg{}", params.len() + 1)
        };
        params.push(Param {
            name,
            optional: optional || questioned,
        });
    }
    params
}

fn split_call(signature: &str) -> Option<(&str, &str)> {
    let open = signature.find('(')?;
    let inner = signature.strip_suffix(')')?;
    Some((&signature[..open], &inner[open + 1..]))
}

/// The entry for one signature, or `None` for rows that are not part of
/// the callable API (event names, option keys, `print`).
fn entry(signature: &str, description: &str) -> Option<Entry> {
    let make = |class: String, name: &str, kind| Entry {
        class,
        name: name.to_owned(),
        kind,
        description: description.trim().to_owned(),
    };
    if let Some((target, list)) = split_call(signature) {
        if let Some((class, name)) = target.split_once(':') {
            return (identifier(class) && identifier(name))
                .then(|| make(class.into(), name, Kind::Method(params(list))));
        }
        let Some((path, name)) = target.rsplit_once('.') else {
            return (target.starts_with("on_") && identifier(target))
                .then(|| make("RotScript".into(), target, Kind::Callback(params(list))));
        };
        if !identifier(name) || !path.split('.').all(identifier) {
            return None;
        }
        let class = match path {
            "vec3" | "euler" => path.to_owned(),
            "editor" => "RotEditor".into(),
            "canvas" => "RotCanvas".into(),
            _ if path == "host" || path.starts_with("host.") => host_class(path),
            _ if path.chars().next().is_some_and(|c| c.is_ascii_uppercase())
                && !path.contains('.') =>
            {
                path.to_owned()
            }
            _ => return None,
        };
        return Some(make(class, name, Kind::Function(params(list))));
    }
    let (path, name) = signature.rsplit_once('.')?;
    if !identifier(name) || !path.split('.').all(identifier) {
        return None;
    }
    if path == "host" || path.starts_with("host.") {
        return Some(make(host_class(path), name, Kind::Field));
    }
    if path == "canvas" {
        return Some(make("RotCanvas".into(), name, Kind::Field));
    }
    (path.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !path.contains('.'))
        .then(|| make(path.to_owned(), name, Kind::Field))
}

/// Every signature row in the reference: the first cell in backticks and
/// the description after it.
fn rows(reference: &str) -> Vec<(&str, &str)> {
    reference
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix("| `")?;
            let (signature, rest) = rest.split_once("` |")?;
            let description = rest.trim().trim_end_matches('|').trim();
            Some((signature, description))
        })
        .collect()
}

fn entries(reference: &str) -> Vec<Entry> {
    let mut seen = std::collections::BTreeSet::new();
    rows(reference)
        .into_iter()
        .filter_map(|(signature, description)| entry(signature, description))
        .filter(|entry| seen.insert((entry.class.clone(), entry.name.clone())))
        .collect()
}

/// The type a callback parameter gets from its name.
fn callback_type(callback: &str, name: &str) -> &'static str {
    match name {
        "host" if callback == "on_predict" => "RotPredictHost",
        "transform" => "RotTransform",
        "properties" => "table",
        "host" => "RotHost",
        "dt" => "number",
        "other" => "Object",
        "name" => "string",
        "contact" => "RotContact",
        _ => "any",
    }
}

fn comment(out: &mut String, description: &str) {
    for line in description.lines() {
        let _ = writeln!(out, "---{line}");
    }
}

/// The annotations file, generated from the reference and the sandbox.
pub(super) fn annotations() -> String {
    let entries = entries(REFERENCE);
    let mut classes: BTreeMap<&str, Vec<&Entry>> = BTreeMap::new();
    for entry in &entries {
        classes.entry(&entry.class).or_default().push(entry);
    }
    let mut out = String::new();
    let _ = writeln!(out, "{ANNOTATIONS_MARK}");
    out.push_str(concat!(
        "-- Rot Engine Lua API for code completion, written by the Rot editor.\n",
        "-- Assets > Create > Lua Completion Files writes it again; edits are lost.\n",
        "-- Type a script's table: ---@type RotScript above local script = { ... }.\n\n",
        "---@class RotTransform\n",
        "---@field translation number[] {x, y, z}\n",
        "---@field rotation number[] Radians about fixed X, then Y, then Z.\n",
        "---@field scale number[] {x, y, z}\n\n",
        "---@class RotContact\n",
        "---@field point number[]\n",
        "---@field normal number[]\n",
        "---@field impulse number\n\n",
        "---@class RotPredictHost\n",
        "---@field move fun(state: table, delta: number[]): table?\n",
        "---@field raycast fun(origin: number[], direction: number[], distance: number): table?\n",
        "---@field properties table\n\n",
    ));
    // Script callbacks first, as one class with optional function fields.
    out.push_str("---@class RotScript\n---@field properties? table\n");
    for entry in classes.remove("RotScript").unwrap_or_default() {
        let Kind::Callback(params) = &entry.kind else {
            continue;
        };
        let typed: Vec<_> = params
            .iter()
            .map(|param| {
                format!(
                    "{}: {}",
                    param.name,
                    callback_type(&entry.name, &param.name)
                )
            })
            .collect();
        let _ = writeln!(
            out,
            "---@field {}? fun({}) {}",
            entry.name,
            typed.join(", "),
            entry.description.replace('\n', " ")
        );
    }
    out.push('\n');
    for (class, members) in &classes {
        let global = matches!(*class, "vec3" | "euler");
        let class_name = if global {
            format!("Rot{}Library", class[..1].to_uppercase() + &class[1..])
        } else {
            (*class).to_owned()
        };
        let _ = writeln!(out, "---@class {class_name}");
        for member in members {
            if let Kind::Field = member.kind {
                let child = format!("{}{}", class, {
                    let mut name = member.name.chars();
                    name.next().map_or(String::new(), |first| {
                        first.to_uppercase().chain(name).collect::<String>()
                    })
                });
                let kind = if member.name == "self" {
                    "Object".to_owned()
                } else if classes.contains_key(child.as_str()) {
                    child
                } else {
                    "any".to_owned()
                };
                let _ = writeln!(
                    out,
                    "---@field {} {kind} {}",
                    member.name,
                    member.description.replace('\n', " ")
                );
            }
        }
        if global {
            let _ = writeln!(out, "{class} = {{}}\n");
        } else {
            let _ = writeln!(out, "local {class} = {{}}\n");
        }
        for member in members {
            let (params, separator) = match &member.kind {
                Kind::Function(params) => (params, '.'),
                Kind::Method(params) => (params, ':'),
                Kind::Field | Kind::Callback(_) => continue,
            };
            comment(&mut out, &member.description);
            for param in params.iter().filter(|param| param.name != "...") {
                let optional = if param.optional { "?" } else { "" };
                let _ = writeln!(out, "---@param {}{optional} any", param.name);
            }
            let names: Vec<_> = params.iter().map(|param| param.name.as_str()).collect();
            let _ = writeln!(
                out,
                "function {class}{separator}{}({}) end\n",
                member.name,
                names.join(", ")
            );
        }
    }
    if classes.contains_key("RotEditor") {
        out.push_str("-- Editor scripts only: game scripts have no `editor`.\n");
        out.push_str("---@type RotEditor\neditor = nil\n");
    }
    out
}

/// The `.luarc.json`: Lua 5.4 syntax (the closest a language server knows
/// to the bundled 5.5), only the standard libraries the sandbox offers,
/// and the annotations file as a library.
pub(super) fn luarc() -> String {
    let value = serde_json::json!({
        LUARC_MARK: "Written by the Rot editor. Remove this line to keep your own changes.",
        "runtime.version": "Lua 5.4",
        "runtime.builtin": {
            "debug": "disable", "io": "disable", "os": "disable",
            "package": "disable", "utf8": "disable", "ffi": "disable",
            "jit": "disable", "bit": "disable", "bit32": "disable",
            "table.clear": "disable", "table.new": "disable"
        },
        "workspace.library": [ANNOTATIONS_FILE],
        "workspace.ignoreDir": ["Builds", "Library", "Temp"],
    });
    serde_json::to_string_pretty(&value).expect("JSON") + "\n"
}

/// What a write did.
#[derive(Debug, PartialEq)]
pub(in crate::scene_editor) enum Outcome {
    Written,
    /// These files exist and the editor did not write them. Nothing was
    /// written; ask before replacing them.
    NotOurs(Vec<&'static str>),
}

fn ours(path: &Path, name: &str) -> std::io::Result<Option<bool>> {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
        Ok(meta) if !meta.is_file() => return Ok(Some(false)),
        Ok(_) => {}
    }
    let bytes = std::fs::read(path)?;
    Ok(Some(if name == LUARC_FILE {
        serde_json::from_slice::<serde_json::Value>(&bytes)
            .is_ok_and(|value| value.get(LUARC_MARK).is_some())
    } else {
        bytes.starts_with(ANNOTATIONS_MARK.as_bytes())
    }))
}

/// Write both files at `root`. A file the editor did not write is replaced
/// only when `replace` is set.
pub(in crate::scene_editor) fn write(root: &Path, replace: bool) -> std::io::Result<Outcome> {
    let files = [(LUARC_FILE, luarc()), (ANNOTATIONS_FILE, annotations())];
    let mut foreign = Vec::new();
    for (name, _) in &files {
        if ours(&root.join(name), name)? == Some(false) {
            foreign.push(*name);
        }
    }
    if !foreign.is_empty() && !replace {
        return Ok(Outcome::NotOurs(foreign));
    }
    for (name, text) in files {
        let temporary = root.join(format!(".{name}.rot-writing"));
        std::fs::write(&temporary, text)?;
        if let Err(error) = std::fs::rename(&temporary, root.join(name)) {
            let _ = std::fs::remove_file(&temporary);
            return Err(error);
        }
    }
    Ok(Outcome::Written)
}

/// The question or the result the editor is showing.
#[derive(Default)]
pub(super) enum State {
    #[default]
    Idle,
    /// These files exist and the editor did not write them.
    Asking(Vec<&'static str>),
    Done(String),
}

impl super::ComponentWorkspace {
    /// Assets > Create > Lua Completion Files.
    pub(super) fn create_lua_completion_files(&mut self) {
        self.write_lua_completion(false);
    }

    fn write_lua_completion(&mut self, replace: bool) {
        let root = super::project_directory(&self.path).to_path_buf();
        self.lua_completion = match write(&root, replace) {
            Ok(Outcome::Written) => State::Done(Text::LuaCompletionWritten.plain().to_owned()),
            Ok(Outcome::NotOurs(files)) => State::Asking(files),
            Err(error) => State::Done(
                Text::LuaCompletionFailed
                    .plain()
                    .replace("{error}", &error.to_string()),
            ),
        };
    }

    /// `project_lua_completion_write` through `rot_tools`. A file the editor
    /// did not write is never replaced here; the creator decides in the
    /// editor.
    pub(super) fn ai_lua_completion(
        &mut self,
    ) -> Result<serde_json::Value, (&'static str, String)> {
        let root = super::project_directory(&self.path).to_path_buf();
        match write(&root, false) {
            Ok(Outcome::Written) => Ok(serde_json::json!({
                "written": [LUARC_FILE, ANNOTATIONS_FILE],
            })),
            Ok(Outcome::NotOurs(files)) => Err((
                "file_not_ours",
                format!(
                    "{} exists and the editor did not write it. Ask the creator to use \
                     Assets > Create > Lua Completion Files in the editor.",
                    files.join(" and ")
                ),
            )),
            Err(error) => Err(("write_failed", error.to_string())),
        }
    }

    pub(super) fn show_lua_completion(&mut self, ctx: &egui::Context) {
        let (title, detail, asking) = match &self.lua_completion {
            State::Idle => return,
            State::Asking(files) => (
                Text::LuaCompletionReplace
                    .plain()
                    .replace("{files}", &files.join(" and ")),
                Text::LuaCompletionReplaceDetail.plain().to_owned(),
                true,
            ),
            State::Done(message) => (
                Text::AssetLuaCompletionFiles.plain().to_owned(),
                message.clone(),
                false,
            ),
        };
        let (close, replace) = egui::Modal::new(egui::Id::unique("lua_completion_files"))
            .frame(editor_theme::dialog_frame(ctx))
            .show(ctx, |ui| {
                ui.heading(title);
                ui.label(detail);
                ui.horizontal_wrapped(|ui| {
                    if asking {
                        let cancel = ui.button(Text::ComponentCancel.plain()).clicked();
                        let replace = editor_theme::primary_button(
                            ui,
                            Text::LuaCompletionReplaceButton.plain(),
                        )
                        .clicked();
                        (cancel, replace)
                    } else {
                        (ui.button(Text::LuaCompletionClose.plain()).clicked(), false)
                    }
                })
                .inner
            })
            .inner;
        if replace {
            self.write_lua_completion(true);
        } else if close
            || ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.lua_completion = State::Idle;
        }
    }
}

use super::{editor_theme, egui, Text};

#[cfg(test)]
#[path = "lua_completion_tests.rs"]
mod tests;
