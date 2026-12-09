//! A scene load behind a loading screen (`host.load_scene_async`). The
//! running scene keeps ticking while the next one is prepared; scripts read
//! the progress as of the start of the tick, and the switch is the ordinary
//! load request, yielded at the end of the first tick that began ready with
//! activation allowed.
//!
//! Progress counts stages, not bytes. A host that prepares the scene on
//! another thread reports its stages before each tick
//! ([`crate::Runtime::report_scene_load_stage`]); otherwise the runtime
//! advances one stage per committed tick, so every run switches on the same
//! tick.
use mlua::{Lua, LuaString, Table, Value};

use super::{SceneCallback, SceneFlow, SceneRequest};
use crate::lua_component::{current_callback, push_script_log};
use crate::ScriptLogLevel;

/// The stages a load passes through: the scene and its manifest, meshes,
/// textures, sounds, animation clips, and preparing the scene.
pub const SCENE_LOAD_STAGES: u8 = 6;

/// A scene load in progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SceneLoad {
    /// Unique within the running scene; a host matches its preparation to
    /// the load with it.
    pub serial: u64,
    /// Canonical file key from Scenes in Build.
    pub file: String,
    /// Stages done, 0 to [`SCENE_LOAD_STAGES`].
    pub stage: u8,
    /// Whether the scene switches as soon as it is ready.
    pub activate: bool,
    /// A host reports this load's stages; the runtime does not count them.
    pub host_reported: bool,
}

impl SceneLoad {
    pub fn is_ready(&self) -> bool {
        self.stage >= SCENE_LOAD_STAGES
    }

    fn progress(&self) -> f64 {
        f64::from(self.stage.min(SCENE_LOAD_STAGES)) / f64::from(SCENE_LOAD_STAGES)
    }
}

/// The scene's load and the serial of the next one.
#[derive(Clone, Debug, Default)]
pub(super) struct LoadState {
    pub(super) current: Option<SceneLoad>,
    /// The load whose activation is the committed request.
    pub(super) activated: Option<u64>,
    serials: u64,
}

/// What a callback pass asked of the load.
#[derive(Debug, Default)]
pub(super) struct LoadWrites {
    /// A new load: its file and whether it activates when ready.
    start: Option<(String, bool)>,
    activate: bool,
}

impl SceneFlow {
    /// Apply a successful pass's load calls. A load, reload, network load
    /// or quit in the same pass replaces the scene's load.
    pub(super) fn commit_load(
        &mut self,
        writes: LoadWrites,
        request: Option<&SceneRequest>,
        net_load: bool,
    ) {
        let state = &mut self.load;
        if request.is_some() || net_load {
            state.current = None;
            return;
        }
        if let Some((file, activate)) = writes.start {
            if state.current.is_none() {
                state.serials += 1;
                state.current = Some(SceneLoad {
                    serial: state.serials,
                    file,
                    stage: 0,
                    activate,
                    host_reported: false,
                });
            }
        }
        if writes.activate {
            if let Some(load) = &mut state.current {
                load.activate = true;
            }
        }
    }

    /// The end of a tick that advanced the game: a load that began the tick
    /// ready, with activation allowed, becomes the scene request; one the
    /// host does not report gains a stage.
    pub(crate) fn end_load_tick(&mut self) {
        let Some(load) = &mut self.load.current else {
            return;
        };
        if load.is_ready() && load.activate {
            if self.request.is_none() && !self.net.has_load() {
                self.request = Some(SceneRequest::Load(load.file.clone()));
                self.load.activated = Some(load.serial);
            }
            self.load.current = None;
        } else if !load.host_reported && !load.is_ready() {
            load.stage += 1;
        }
    }
}

impl SceneFlow {
    pub(crate) fn clear_activated_load(&mut self) {
        self.load.activated = None;
    }
}

impl crate::Runtime {
    /// The scene load in progress, if a script started one.
    pub fn scene_load(&self) -> Option<&SceneLoad> {
        self.scene_flow.load.current.as_ref()
    }

    /// The host prepares load `serial` itself: report its stages done before
    /// each tick. From the first report on, the runtime stops counting.
    /// Ignored when that load is no longer in progress.
    pub fn report_scene_load_stage(&mut self, serial: u64, stage: u8) {
        if let Some(load) = self
            .scene_flow
            .load
            .current
            .as_mut()
            .filter(|load| load.serial == serial)
        {
            load.host_reported = true;
            load.stage = stage.min(SCENE_LOAD_STAGES);
        }
    }

    /// The host could not prepare load `serial`: the load ends, the running
    /// scene goes on, and the reason reaches the Console as a warning.
    pub fn fail_scene_load(&mut self, serial: u64, reason: &str) {
        let state = &mut self.scene_flow.load;
        let Some(load) = state.current.take_if(|load| load.serial == serial) else {
            return;
        };
        self.script_logs.push(crate::ScriptLog {
            binding_id: String::new(),
            object_id: String::new(),
            level: ScriptLogLevel::Warning,
            message: format!("Scene load of {:?} failed. {reason}", load.file),
            location: None,
        });
    }

    /// The load whose activation is the committed scene request, so a host
    /// can switch to the scene it prepared. `None` for any other request.
    pub fn activated_scene_load(&self) -> Option<u64> {
        self.scene_flow
            .load
            .activated
            .filter(|_| matches!(self.scene_flow.request, Some(SceneRequest::Load(_))))
    }
}

impl SceneCallback {
    /// The load as it was at the start of this tick, or one this pass
    /// started.
    fn has_load(&self) -> bool {
        self.load.is_some() || self.writes.borrow().load.start.is_some()
    }

    /// Stage a load of a listed scene. `false` when one is already in
    /// progress; the call is then ignored. Quit still wins.
    fn load_async(&self, name: &str, activate: bool) -> mlua::Result<bool> {
        let file = self.find(name)?.0.clone();
        if self.has_load() {
            return Ok(false);
        }
        let mut writes = self.writes.borrow_mut();
        match writes.request {
            Some(SceneRequest::Quit) => return Ok(true),
            // The last load call of a pass wins.
            Some(_) => writes.request = None,
            None => {}
        }
        writes.load.start = Some((file, activate));
        Ok(true)
    }

    /// A plain load, reload or quit replaces an async load from this pass.
    pub(super) fn drop_staged_load(writes: &mut super::SceneWrites) {
        writes.load.start = None;
        writes.load.activate = false;
    }

    fn progress(&self) -> f64 {
        self.load.as_ref().map_or(0.0, SceneLoad::progress)
    }

    fn ready(&self) -> bool {
        self.load.as_ref().is_some_and(SceneLoad::is_ready)
    }

    /// Allow the load to switch once ready. `false` without a load.
    fn activate(&self) -> bool {
        if !self.has_load() {
            return false;
        }
        self.writes.borrow_mut().load.activate = true;
        true
    }
}

fn warn(lua: &Lua, message: &str) -> mlua::Result<()> {
    push_script_log(
        lua,
        ScriptLogLevel::Warning,
        Value::String(lua.create_string(message)?),
    )
}

/// Register `host.load_scene_async`, `host.scene_load_progress`,
/// `host.scene_load_ready` and `host.activate_scene`.
pub(crate) fn register(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.raw_set(
        "load_scene_async",
        lua.create_function(|lua, (name, options): (LuaString, Option<Table>)| {
            let activate = match options {
                Some(options) => match options.get::<Value>("activate")? {
                    Value::Nil => true,
                    Value::Boolean(activate) => activate,
                    _ => {
                        return Err(mlua::Error::runtime(
                            "host.load_scene_async: activate must be true or false",
                        ))
                    }
                },
                None => true,
            };
            let name = name.to_str()?;
            let started = current_callback(lua)?
                .scene
                .load_async(name.as_ref(), activate)?;
            if !started {
                warn(
                    lua,
                    "host.load_scene_async ignored: a scene load is already in progress.",
                )?;
            }
            Ok(())
        })?,
    )?;
    host.raw_set(
        "scene_load_progress",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.progress()))?,
    )?;
    host.raw_set(
        "scene_load_ready",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.ready()))?,
    )?;
    host.raw_set(
        "activate_scene",
        lua.create_function(|lua, ()| {
            let activated = current_callback(lua)?.scene.activate();
            if !activated {
                warn(
                    lua,
                    "host.activate_scene ignored: no scene load is in progress.",
                )?;
            }
            Ok(())
        })?,
    )?;
    Ok(())
}
