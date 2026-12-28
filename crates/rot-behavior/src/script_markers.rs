//! Named stretches of script time: `host.profile.scope`, `begin` and
//! `finish`. A marker is timed only while a script profile capture runs
//! (the editor's Profiler, or a Development Build's), with the same clock
//! as the callback rows. It returns nothing to the script and changes no
//! game state; with no capture a call is one table read and a branch.
//!
//! Each marker row belongs to the callback that ran it and to the marker
//! open around it, so nesting shows as a tree under the callback's row.
use crate::script_profile::Totals;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Longest marker name kept, in bytes; a longer one is cut at a character.
pub const MAX_NAME_BYTES: usize = 64;
/// Distinct names in one Play session; later names share the Other row.
pub const MAX_NAMES: usize = 256;
/// Markers open inside one callback at once; deeper ones are not timed.
pub const MAX_DEPTH: usize = 16;
/// Marker rows one report keeps.
const MAX_ROWS: usize = 1024;
/// The row that names past [`MAX_NAMES`], and names that are not text, share.
pub const OTHER: &str = "Other markers";
const NONE: u32 = u32::MAX;

/// What a marker row is counted under.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct RowKey {
    /// The callback context, an index into the capture's contexts.
    pub(crate) context: u32,
    pub(crate) parent: u32,
    pub(crate) name: u16,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Accumulated {
    pub(crate) key: RowKey,
    pub(crate) totals: Totals,
    pub(crate) worst: Duration,
}

#[derive(Clone, Copy, Debug)]
struct Open {
    /// The row it adds to; NONE when it is past the depth limit.
    row: u32,
    start: Instant,
    /// The callback interval it opened in: the stack depth then.
    level: usize,
}

/// One warning a Play session gives at most once.
#[derive(Clone, Copy, Debug, Default)]
struct Warned {
    names: bool,
    depth: bool,
    open: bool,
}

#[derive(Debug)]
pub(crate) struct Markers {
    names: HashMap<Box<str>, u16>,
    list: Vec<Box<str>>,
    pub(crate) rows: Vec<Accumulated>,
    index: HashMap<RowKey, u32>,
    open: Vec<Open>,
    pub(crate) limited: bool,
    warned: Warned,
    /// A warning for the script, taken by the next caller that can log it.
    pub(crate) warning: Option<String>,
}

impl Default for Markers {
    fn default() -> Self {
        let mut markers = Self {
            names: HashMap::new(),
            list: Vec::new(),
            rows: Vec::new(),
            index: HashMap::new(),
            open: Vec::new(),
            limited: false,
            warned: Warned::default(),
            warning: None,
        };
        markers.new_session();
        markers
    }
}

/// `name` cut to [`MAX_NAME_BYTES`] at a character boundary.
fn short(name: &str) -> &str {
    if name.len() <= MAX_NAME_BYTES {
        return name;
    }
    let mut end = MAX_NAME_BYTES;
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    &name[..end]
}

impl Markers {
    /// A new Play session: names and once-only warnings start afresh.
    pub(crate) fn new_session(&mut self) {
        self.names.clear();
        self.list.clear();
        self.list.push(OTHER.into());
        self.names.insert(OTHER.into(), 0);
        self.warned = Warned::default();
        self.warning = None;
    }

    pub(crate) fn name(&self, id: u16) -> &str {
        &self.list[usize::from(id)]
    }

    fn name_id(&mut self, name: Option<&str>) -> u16 {
        let Some(name) = name.map(short) else {
            return 0;
        };
        if let Some(&id) = self.names.get(name) {
            return id;
        }
        if self.list.len() > MAX_NAMES {
            if !std::mem::replace(&mut self.warned.names, true) {
                self.warning = Some(format!(
                    "host.profile: over {MAX_NAMES} marker names this Play; \
                     later ones show as {OTHER}."
                ));
            }
            return 0;
        }
        let id = self.list.len() as u16;
        self.list.push(name.into());
        self.names.insert(name.into(), id);
        id
    }

    /// Open a marker inside the callback interval at `level` (the stack
    /// depth, at least 1) whose context is `context`.
    pub(crate) fn open(&mut self, name: Option<&str>, level: usize, context: u32, now: Instant) {
        let depth = self
            .open
            .iter()
            .rev()
            .take_while(|o| o.level == level)
            .count();
        if depth >= MAX_DEPTH || context == NONE {
            if depth >= MAX_DEPTH && !std::mem::replace(&mut self.warned.depth, true) {
                self.warning = Some(format!(
                    "host.profile: markers nest deeper than {MAX_DEPTH}; deeper ones are not timed."
                ));
            }
            self.open.push(Open {
                row: NONE,
                start: now,
                level,
            });
            return;
        }
        let parent = self
            .open
            .last()
            .filter(|o| o.level == level)
            .map_or(NONE, |o| o.row);
        let key = RowKey {
            context,
            // A marker under one that is not timed is not timed either.
            parent,
            name: self.name_id(name),
        };
        let row = if depth > 0 && parent == NONE {
            NONE
        } else if let Some(&row) = self.index.get(&key) {
            row
        } else if self.rows.len() < MAX_ROWS {
            let row = self.rows.len() as u32;
            self.rows.push(Accumulated {
                key,
                totals: Totals::default(),
                worst: Duration::ZERO,
            });
            self.index.insert(key, row);
            row
        } else {
            self.limited = true;
            NONE
        };
        self.open.push(Open {
            row,
            start: now,
            level,
        });
    }

    fn record(&mut self, open: Open, end: Instant) {
        if let Some(row) = self.rows.get_mut(open.row as usize) {
            let elapsed = end.saturating_duration_since(open.start);
            row.totals.time = row.totals.time.saturating_add(elapsed);
            row.totals.calls += 1;
            row.worst = row.worst.max(elapsed);
        }
    }

    /// Close the innermost marker opened in the interval at `level`. One
    /// opened in an outer callback, or none, leaves nothing to close.
    pub(crate) fn close(&mut self, level: usize, now: Instant) {
        if let Some(open) = self.open.pop_if(|o| o.level == level) {
            self.record(open, now);
        }
    }

    /// The callback interval at `level` ended at `end`: close what it left
    /// open, with one warning a session. `callback` names it.
    pub(crate) fn end_interval(&mut self, level: usize, end: Instant, callback: &str) {
        let mut first = None;
        while self.open.last().is_some_and(|o| o.level >= level) {
            let open = self.open.pop().expect("checked last");
            if open.row != NONE {
                first = Some(open.row);
            }
            self.record(open, end);
        }
        if let Some(row) = first.filter(|_| !self.warned.open) {
            self.warned.open = true;
            let name = self.name(self.rows[row as usize].key.name).to_owned();
            self.warning = Some(format!(
                "host.profile: marker \"{name}\" was still open when {callback} ended; \
                 closed there."
            ));
        }
    }

    /// Start a new report: rows go, names stay for the session.
    pub(crate) fn take_rows(&mut self) -> (Vec<Accumulated>, bool) {
        self.index.clear();
        self.open.clear();
        (
            std::mem::take(&mut self.rows),
            std::mem::take(&mut self.limited),
        )
    }
}

/// The Lua side: `scope`, `begin` and `finish`, which do nothing but read
/// `on[1]` while no capture runs. `open` and `close` are the timed calls.
pub(crate) fn namespace(lua: &mlua::Lua, on: &mlua::Table) -> mlua::Result<mlua::Table> {
    use crate::lua_component::current_callback;
    let open = lua.create_function(|lua, name: mlua::Value| {
        if let Ok(snapshot) = current_callback(lua) {
            if let Some(capture) = &snapshot.capture {
                let name = match &name {
                    mlua::Value::String(text) => text.to_str().ok(),
                    _ => None,
                };
                capture.open_marker(name.as_deref());
                snapshot.log_profile_warning(None);
            }
        }
        Ok(())
    })?;
    let close = lua.create_function(|lua, ()| {
        if let Ok(snapshot) = current_callback(lua) {
            if let Some(capture) = &snapshot.capture {
                capture.close_marker();
            }
        }
        Ok(())
    })?;
    let globals = lua.globals();
    let (scope, begin, finish): (mlua::Function, mlua::Function, mlua::Function) = lua
        .load(
            r#"
            local on, open, close, pcall, error = ...
            local function done(ok, ...)
                close()
                if ok then return ... end
                error((...), 0)
            end
            local function scope(name, fn, ...)
                if on[1] then
                    open(name)
                    return done(pcall(fn, ...))
                end
                return fn(...)
            end
            local function begin(name)
                if on[1] then open(name) end
            end
            local function finish()
                if on[1] then close() end
            end
            return scope, begin, finish
            "#,
        )
        .set_name("=rot_profile")
        .call((
            on.clone(),
            open,
            close,
            globals.raw_get::<mlua::Function>("pcall")?,
            globals.raw_get::<mlua::Function>("error")?,
        ))?;
    let table = lua.create_table_with_capacity(0, 3)?;
    table.raw_set("scope", scope)?;
    table.raw_set("begin", begin)?;
    table.raw_set("finish", finish)?;
    Ok(table)
}
