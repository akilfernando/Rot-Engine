//! Calls between Scripts: the functions a script offers with
//! `functions = { ... }`, `Object:script` and the `Script` handle.
//!
//! A call runs the other script's function at once, as that script: its
//! `host.self`, transform writes and profiler time are its own. Values
//! cross by copy under the event payload rules, and calls share the event
//! nesting limit and the caller's instruction budget.
use super::*;
use mlua::MultiValue;
use rot_scene::component_scene::ObjectNode;
use rot_scene::BehaviorBinding;

/// What another script reaches on one Script instance. The Module and the
/// per-slot side table share it, so a hot reload swaps both together.
#[derive(Debug)]
pub(crate) struct CallTarget {
    functions: Option<Table>,
    host: Table,
    props: RefCell<Table>,
    started: Cell<bool>,
    /// The loaded source's hash, so a debugger stop inside a call names it.
    source_hash: RefCell<String>,
    /// `on_save()`, which `host.save.objects` calls on this script.
    on_save: Option<Function>,
}

impl CallTarget {
    pub(super) fn new(
        functions: Option<Table>,
        host: Table,
        props: Table,
        on_save: Option<Function>,
    ) -> Rc<Self> {
        Rc::new(Self {
            functions,
            host,
            props: RefCell::new(props),
            started: Cell::new(false),
            source_hash: RefCell::default(),
            on_save,
        })
    }

    pub(crate) fn set_source_hash(&self, hash: &str) {
        hash.clone_into(&mut self.source_hash.borrow_mut());
    }

    pub(super) fn source_hash(&self) -> String {
        self.source_hash.borrow().clone()
    }

    /// `on_save` once this script has started, for `host.save.objects`.
    pub(super) fn save_callback(&self) -> Option<&Function> {
        self.on_save.as_ref().filter(|_| self.started.get())
    }

    pub(super) fn set_props(&self, props: Table) {
        *self.props.borrow_mut() = props;
    }

    pub(super) fn mark_started(&self) {
        self.started.set(true);
    }
}

#[derive(Clone, Debug, Default)]
enum Slot {
    /// Not loaded yet: startup has not reached it, or its object is gone.
    #[default]
    Pending,
    /// A legacy `update` script or a state API script, which keeps no module.
    Legacy,
    Ready(Rc<CallTarget>),
}

/// The call targets of a Play session by script slot, and the slots whose
/// Lua ran in this tick outside their own callback: event listeners and
/// callees. A failed tick marks those slots so the next step is refused.
#[derive(Debug, Default)]
pub(crate) struct ScriptCalls {
    slots: RefCell<Vec<Slot>>,
    ran: RefCell<Vec<usize>>,
}

impl ScriptCalls {
    pub(crate) fn new(count: usize) -> Rc<Self> {
        Rc::new(Self {
            slots: RefCell::new(vec![Slot::Pending; count]),
            ran: RefCell::default(),
        })
    }

    /// Publish what a loaded slot offers: its module's target, or nothing
    /// for a script that keeps no module.
    pub(crate) fn publish(&self, index: usize, module: Option<&Module>) {
        let slot = module.map_or(Slot::Legacy, |module| Slot::Ready(Rc::clone(&module.call)));
        let mut slots = self.slots.borrow_mut();
        if slots.len() <= index {
            slots.resize(index + 1, Slot::Pending);
        }
        slots[index] = slot;
    }

    /// Forget a slot whose object left the scene.
    pub(crate) fn clear(&self, index: usize) {
        if let Some(slot) = self.slots.borrow_mut().get_mut(index) {
            *slot = Slot::Pending;
        }
    }

    /// The loaded target of a slot, or `None` before it starts or for a
    /// script that keeps no module.
    pub(super) fn ready(&self, index: usize) -> Option<Rc<CallTarget>> {
        match self.slot(index) {
            Slot::Ready(target) => Some(target),
            Slot::Pending | Slot::Legacy => None,
        }
    }

    fn slot(&self, index: usize) -> Slot {
        self.slots.borrow().get(index).cloned().unwrap_or_default()
    }

    pub(crate) fn note_ran(&self, index: usize) {
        let mut ran = self.ran.borrow_mut();
        if !ran.contains(&index) {
            ran.push(index);
        }
    }

    pub(crate) fn take_ran(&self) -> Vec<usize> {
        self.ran.take()
    }
}

/// The name `Object:script` matches: the file stem of the script's path.
pub(super) fn script_name<'a>(scene: &'a ComponentScene, source_id: &'a str) -> &'a str {
    let path = scene
        .script_files
        .get(source_id)
        .map(|file| file.path.as_str())
        .or_else(|| {
            scene
                .sources
                .get(source_id)
                .and_then(|source| source.label.as_deref())
        })
        .unwrap_or(source_id);
    let file = path.rsplit('/').next().unwrap_or(path);
    file.strip_suffix(".lua").unwrap_or(file)
}

/// The module's `functions` table as a copy taken at load, or None without one.
pub(super) fn offered_functions(lua: &Lua, module: &Table) -> mlua::Result<Option<Table>> {
    let table = match module.raw_get::<Value>("functions")? {
        Value::Nil => return Ok(None),
        Value::Table(table) => table,
        _ => {
            return Err(mlua::Error::runtime(
                "functions must be a table of named functions",
            ))
        }
    };
    let copy = lua.create_table()?;
    for pair in table.pairs::<Value, Value>() {
        let (name, function) = pair?;
        match (&name, function) {
            (Value::String(text), Value::Function(function))
                if !text.as_bytes().is_empty() && text.as_bytes().len() <= 128 =>
            {
                copy.raw_set(name, function)?;
            }
            _ => {
                return Err(mlua::Error::runtime(
                    "functions must map names of 1 to 128 bytes to functions",
                ))
            }
        }
    }
    Ok(Some(copy))
}

/// `Object:script(name [, id])`: the first Script on the object whose file
/// is `name`, or the one with component ID `id`.
pub(super) fn find(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    name: &LuaString,
    id: Option<&LuaString>,
) -> mlua::Result<Option<AnyUserData>> {
    let (Ok(name), Ok(id)) = (name.to_str(), id.map(LuaString::to_str).transpose()) else {
        return Ok(None);
    };
    let scene = &snapshot.lookup.scene;
    let object = &scene.objects[owner];
    object
        .components
        .iter()
        .find_map(|component| {
            let Component::Script { binding, .. } = &component.kind else {
                return None;
            };
            (id.as_ref().is_none_or(|id| id.as_ref() == component.id)
                && script_name(scene, &binding.source_id) == name.as_ref())
            .then(|| script_handle(snapshot, object, &component.id, &binding.source_id))
        })
        .map(|handle| lua.create_userdata(handle))
        .transpose()
}

/// `Object:script_with_function(name)`: the first enabled, started Script on
/// the object that offers the function `name`, in component order, as a
/// Script Task picks one. Without such a script, the first that has not
/// started, so `Script:call` says why. With neither, `nil` and the reason. A
/// disabled script is not loaded, so what it offers is not known.
pub(super) fn find_offering(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    name: &LuaString,
) -> mlua::Result<(Option<AnyUserData>, Option<String>)> {
    let object = &snapshot.lookup.scene.objects[owner];
    let calls = snapshot
        .calls
        .as_ref()
        .ok_or_else(|| mlua::Error::runtime("Script calls require a running game"))?;
    let mut scripts = 0;
    let mut off = false;
    // 0 can run now, 1 offers it and is starting, 2 is not loaded yet.
    let mut best: Option<(u8, &str, &str)> = None;
    for component in &object.components {
        let Component::Script { binding, .. } = &component.kind else {
            continue;
        };
        scripts += 1;
        if !(component.enabled && binding.enabled) {
            off = true;
            continue;
        }
        let Some(index) = snapshot.lookup.slot_index(&component.id) else {
            continue;
        };
        let rank = match calls.slot(index) {
            Slot::Legacy => continue,
            Slot::Pending => 2,
            Slot::Ready(target) => {
                let offered = target
                    .functions
                    .as_ref()
                    .map(|functions| functions.raw_get::<Option<Function>>(name))
                    .transpose()?
                    .flatten();
                if offered.is_none() {
                    continue;
                }
                u8::from(!target.started.get())
            }
        };
        if best.is_none_or(|(known, ..)| rank < known) {
            best = Some((rank, &component.id, &binding.source_id));
        }
    }
    if let Some((_, id, source)) = best {
        let handle = script_handle(snapshot, object, id, source);
        return Ok((Some(lua.create_userdata(handle)?), None));
    }
    let object = &object.name;
    let reason = if scripts == 0 {
        format!("\"{object}\" has no script")
    } else {
        format!(
            "no {}script on \"{object}\" offers a function \"{}\"",
            if off { "enabled " } else { "" },
            name.to_string_lossy()
        )
    };
    Ok((None, Some(reason)))
}

fn script_handle(
    snapshot: &CallbackSnapshot,
    object: &ObjectNode,
    id: &str,
    source_id: &str,
) -> ScriptHandle {
    ScriptHandle {
        session: Rc::downgrade(&snapshot.lookup.session),
        id: id.to_owned(),
        owner: object.id.clone(),
        name: script_name(&snapshot.lookup.scene, source_id).to_owned(),
        object_name: object.name.clone(),
    }
}

/// `Object:script`: one Script component, resolved by its component ID on
/// each use so it survives a hot reload of that script.
#[derive(Clone)]
pub(crate) struct ScriptHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
    pub(super) name: String,
    pub(super) object_name: String,
}

impl ScriptHandle {
    fn fail(&self, problem: &str) -> mlua::Error {
        mlua::Error::runtime(format!(
            "Script \"{}\" on \"{}\" {problem}",
            self.name, self.object_name
        ))
    }

    /// The object row and binding of this Script in the running scene.
    fn locate<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> mlua::Result<(usize, bool, &'a BehaviorBinding)> {
        if !snapshot.owns(&self.session) {
            return Err(self.fail("is from a scene that is no longer loaded"));
        }
        let owner = snapshot
            .lookup
            .ids
            .get(&self.owner)
            .copied()
            .ok_or_else(|| self.fail("was destroyed"))?;
        snapshot.lookup.scene.objects[owner]
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::Script { binding, .. } if component.id == self.id => {
                    Some((owner, component.enabled && binding.enabled, binding))
                }
                _ => None,
            })
            .ok_or_else(|| self.fail("was destroyed"))
    }

    fn active(snapshot: &CallbackSnapshot, owner: usize) -> bool {
        let mut index = Some(owner);
        while let Some(object) = index {
            if !snapshot.object_enabled(object) {
                return false;
            }
            index = snapshot.lookup.parents[object];
        }
        true
    }

    /// The loaded target of this Script, whatever its object's state.
    fn target(&self, snapshot: &CallbackSnapshot) -> mlua::Result<(usize, Rc<CallTarget>)> {
        let (_, enabled, _) = self.locate(snapshot)?;
        if !enabled {
            return Err(self.fail("is disabled"));
        }
        let calls = snapshot
            .calls
            .as_ref()
            .ok_or_else(|| mlua::Error::runtime("Script calls require a running game"))?;
        let Some(index) = snapshot.lookup.slot_index(&self.id) else {
            return Err(self.fail("is a legacy or state script with no functions"));
        };
        match calls.slot(index) {
            Slot::Ready(target) => Ok((index, target)),
            Slot::Legacy => Err(self.fail("is a legacy or state script with no functions")),
            Slot::Pending => Err(self.fail("has not started yet")),
        }
    }

    /// The target and function a call runs, checked in the order the
    /// Lua reference lists.
    fn callable(
        &self,
        snapshot: &CallbackSnapshot,
        name: &LuaString,
    ) -> mlua::Result<(usize, Rc<CallTarget>, Function)> {
        let (owner, enabled, _) = self.locate(snapshot)?;
        if !enabled {
            return Err(self.fail("is disabled"));
        }
        if !Self::active(snapshot, owner) {
            return Err(self.fail("is on an inactive object"));
        }
        let (index, target) = self.target(snapshot)?;
        if !target.started.get() {
            return Err(self.fail("has not started yet"));
        }
        let function = target
            .functions
            .as_ref()
            .map(|functions| functions.raw_get::<Option<Function>>(name))
            .transpose()?
            .flatten();
        let Some(function) = function else {
            let name = name.to_string_lossy();
            return Err(self.fail(&format!("offers no function \"{name}\"")));
        };
        Ok((index, target, function))
    }
}

struct CallCursorGuard<'a> {
    cell: &'a Cell<Option<usize>>,
    previous: Option<usize>,
}

impl Drop for CallCursorGuard<'_> {
    fn drop(&mut self) {
        self.cell.set(self.previous);
    }
}

fn copy_values(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    values: &MultiValue,
) -> mlua::Result<MultiValue> {
    let mut budget = 0;
    let payloads = values
        .iter()
        .map(|value| SafePayload::from_lua_as(value, snapshot, 0, &mut budget, "Script:call value"))
        .collect::<mlua::Result<Vec<_>>>()?;
    payloads
        .iter()
        .map(|payload| payload.to_lua(lua, &snapshot.lookup.session))
        .collect()
}

fn call(
    lua: &Lua,
    handle: &ScriptHandle,
    name: &LuaString,
    args: MultiValue,
) -> mlua::Result<MultiValue> {
    let snapshot = current_callback(lua)?;
    let (index, target, function) = handle.callable(&snapshot, name)?;
    let events = snapshot
        .events
        .as_ref()
        .ok_or_else(|| mlua::Error::runtime("Script calls require a running game"))?;
    let args = copy_values(lua, &snapshot, &args)?;
    {
        let mut bus = events.borrow_mut();
        if bus.depth >= MAX_EVENT_DEPTH {
            return Err(mlua::Error::runtime(
                "nested Script:call and event depth exceeded limit (8)",
            ));
        }
        bus.depth += 1;
    }
    let _depth = EventDepthGuard(events);
    if let Some(calls) = &snapshot.calls {
        calls.note_ran(index);
    }
    // A call from a batched on_update logs the callee's transform writes at
    // the caller's place, so they apply in call order as on the slot path.
    let previous = snapshot.call_cursor.get();
    if previous.is_none()
        && snapshot.batch_state.is_some()
        && snapshot.batch_override_depth.get() == 0
    {
        snapshot.call_cursor.set(Some(snapshot.current_cursor()));
    }
    let _cursor = CallCursorGuard {
        cell: &snapshot.call_cursor,
        previous,
    };
    let _slot = push_slot_override(&snapshot, index);
    // A breakpoint in the called function stops as that script; the caller's
    // context returns when the guard drops, after an error too.
    let _debug = crate::debug::CalledScript::enter(lua, |phase| crate::debug::Context {
        source_id: handle
            .locate(&snapshot)
            .map(|(_, _, binding)| binding.source_id.clone())
            .unwrap_or_default(),
        source_hash: target.source_hash(),
        binding_id: handle.id.clone(),
        object_id: Some(handle.owner.clone()),
        phase,
    });
    let mut values = MultiValue::with_capacity(args.len() + 2);
    values.push_back(Value::Table(target.props.borrow().clone()));
    values.push_back(Value::Table(target.host.clone()));
    values.extend(args);
    let name_text = name.to_string_lossy();
    let results: mlua::Result<MultiValue> = snapshot.profile(
        index,
        Profile::Call,
        &function,
        None,
        Some(&name_text),
        || function.call(values),
    );
    let results = results.map_err(|error| {
        if waited(&error) {
            handle.fail(&format!(
                "cannot wait inside a called function (\"{name_text}\"); start a coroutine there"
            ))
        } else {
            error
        }
    })?;
    copy_values(lua, &snapshot, &results)
}

/// Whether an error is Lua's refusal to yield through a host call, which is
/// what `host.wait` in a called function meets.
fn waited(error: &mlua::Error) -> bool {
    match error {
        mlua::Error::RuntimeError(message) => {
            let first = message.lines().next().unwrap_or_default();
            first.ends_with("attempt to yield across a C-call boundary")
                || first.ends_with("attempt to yield from outside a coroutine")
        }
        mlua::Error::CallbackError { cause, .. } | mlua::Error::WithContext { cause, .. } => {
            waited(cause)
        }
        _ => false,
    }
}

/// The function a Script Task or Script Check calls: the first started,
/// enabled Script on `owner` that offers `name`, in component order.
pub(super) struct TreeFunction {
    index: usize,
    target: Rc<CallTarget>,
    function: Function,
    binding_id: String,
    source_id: String,
    owner_id: String,
}

pub(super) fn tree_function(
    snapshot: &CallbackSnapshot,
    owner: usize,
    name: &str,
) -> mlua::Result<Option<TreeFunction>> {
    let Some(calls) = snapshot.calls.as_ref() else {
        return Ok(None);
    };
    let object = &snapshot.lookup.scene.objects[owner];
    for component in &object.components {
        let Component::Script { binding, .. } = &component.kind else {
            continue;
        };
        if !component.enabled || !binding.enabled {
            continue;
        }
        let Some(index) = snapshot.lookup.slot_index(&component.id) else {
            continue;
        };
        let Some(target) = calls.ready(index).filter(|target| target.started.get()) else {
            continue;
        };
        let function = target
            .functions
            .as_ref()
            .map(|functions| functions.raw_get::<Option<Function>>(name))
            .transpose()?
            .flatten();
        if let Some(function) = function {
            return Ok(Some(TreeFunction {
                index,
                target,
                function,
                binding_id: component.id.clone(),
                source_id: binding.source_id.clone(),
                owner_id: object.id.clone(),
            }));
        }
    }
    Ok(None)
}

/// Call a tree node's function as its own script, with `(props, host,
/// ...args)`, and return its first result.
pub(super) fn call_tree_function(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    found: &TreeFunction,
    name: &str,
    args: impl IntoIterator<Item = Value>,
) -> mlua::Result<Value> {
    if let Some(calls) = &snapshot.calls {
        calls.note_ran(found.index);
    }
    let _slot = push_slot_override(snapshot, found.index);
    let _debug = crate::debug::CalledScript::enter(lua, |phase| crate::debug::Context {
        source_id: found.source_id.clone(),
        source_hash: found.target.source_hash(),
        binding_id: found.binding_id.clone(),
        object_id: Some(found.owner_id.clone()),
        phase,
    });
    let mut values = MultiValue::new();
    values.push_back(Value::Table(found.target.props.borrow().clone()));
    values.push_back(Value::Table(found.target.host.clone()));
    values.extend(args);
    let results: MultiValue = snapshot.profile(
        found.index,
        Profile::Call,
        &found.function,
        None,
        Some(name),
        || found.function.call(values),
    )?;
    Ok(results.into_iter().next().unwrap_or(Value::Nil))
}

/// A value read through `Script.properties`: data and handles as they are,
/// tables as copies, and functions and coroutines as nil.
fn copy_out(lua: &Lua, value: Value, depth: usize) -> mlua::Result<Value> {
    match value {
        Value::Table(table) => {
            if depth >= MAX_PAYLOAD_DEPTH {
                return Err(mlua::Error::runtime(
                    "Script.properties tables nest deeper than 4",
                ));
            }
            let copy = lua.create_table()?;
            for pair in table.pairs::<Value, Value>() {
                let (key, value) = pair?;
                let key = copy_out(lua, key, depth + 1)?;
                if !key.is_nil() {
                    copy.raw_set(key, copy_out(lua, value, depth + 1)?)?;
                }
            }
            Ok(Value::Table(copy))
        }
        Value::Function(_) | Value::Thread(_) => Ok(Value::Nil),
        value => Ok(value),
    }
}

/// `Script.properties`: a read-only view of the other script's current
/// properties table.
struct PropertiesView(ScriptHandle);

impl PropertiesView {
    fn props(&self, lua: &Lua) -> mlua::Result<Table> {
        let snapshot = current_callback(lua)?;
        let (_, target) = self.0.target(&snapshot)?;
        let props = target.props.borrow().clone();
        Ok(props)
    }
}

impl UserData for PropertiesView {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_meta_method(MetaMethod::Index, |lua, view, key: Value| {
            let value = view.props(lua)?.raw_get::<Value>(key)?;
            copy_out(lua, value, 0)
        });
        methods.add_meta_method(
            MetaMethod::NewIndex,
            |_, _, (_, _): (Value, Value)| -> mlua::Result<()> {
                Err(mlua::Error::runtime("Script.properties is read-only"))
            },
        );
        methods.add_meta_method(MetaMethod::Len, |lua, view, ()| {
            Ok(view.props(lua)?.raw_len())
        });
        methods.add_meta_method(MetaMethod::Pairs, |lua, view, ()| {
            let copy = copy_out(lua, Value::Table(view.props(lua)?), 0)?;
            let next: Function = lua.globals().raw_get("next")?;
            Ok((next, copy, Value::Nil))
        });
    }
}

impl UserData for ScriptHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("properties", |lua, handle| {
            // Check now so a stale handle fails where it is read.
            handle.target(&*current_callback(lua)?)?;
            lua.create_userdata(PropertiesView(handle.clone()))
        });
        fields.add_field_method_get("object", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let (owner, _, _) = handle.locate(&snapshot)?;
            snapshot.lookup.object_handle(lua, owner)
        });
        fields.add_field_method_get("enabled", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.locate(&snapshot)?.1)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method(
            "call",
            |lua, handle, (name, args): (LuaString, MultiValue)| call(lua, handle, &name, args),
        );
    }
}
