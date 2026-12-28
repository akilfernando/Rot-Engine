//! The device in use for scripts: `host.input_device`, the prompt names
//! that go with it (`host.binding_prompt`) and the
//! `on_input_device_changed` callback.
use mlua::{Lua, Table, Value};
use rot_scene::input::{InputDevice, MAX_GAMEPADS};

use super::*;

/// An optional gamepad slot argument, from 1 to 4, as an index from 0.
fn slot_argument(function: &str, slot: Value) -> mlua::Result<Option<usize>> {
    let number = match slot {
        Value::Nil => return Ok(None),
        Value::Integer(slot) => Some(slot),
        Value::Number(slot) if slot.fract() == 0.0 => Some(slot as i64),
        _ => None,
    };
    number
        .filter(|slot| (1..=MAX_GAMEPADS as i64).contains(slot))
        .map(|slot| Some(slot as usize - 1))
        .ok_or_else(|| {
            mlua::Error::runtime(format!(
                "host.{function} takes a gamepad slot from 1 to {MAX_GAMEPADS}, or none"
            ))
        })
}

pub(crate) fn install(lua: &Lua, host: &Table) -> mlua::Result<()> {
    host.raw_set(
        "input_device",
        lua.create_function(|lua, slot: Value| {
            let slot = slot_argument("input_device", slot)?;
            let snapshot = current_callback(lua)?;
            let device = match slot {
                None => Some(snapshot.input.input_device()),
                // A slot reads its pad alone, so that is what its player uses.
                Some(slot) => snapshot
                    .input
                    .pads()
                    .connected(slot)
                    .then_some(InputDevice::Gamepad),
            };
            Ok(device.map(InputDevice::id))
        })?,
    )?;
    host.raw_set(
        "binding_prompt",
        lua.create_function(|lua, (action, slot): (LuaString, Value)| {
            let slot = slot_argument("binding_prompt", slot)?;
            let snapshot = current_callback(lua)?;
            let action = action.to_str()?;
            let bindings = snapshot
                .input
                .binding_view()
                .filter(|bindings| bindings.actions().contains_key(action.as_ref()))
                .ok_or_else(|| mlua::Error::runtime(format!("unknown input action '{action}'")))?;
            let device = match slot {
                None => snapshot.input.input_device(),
                Some(_) => InputDevice::Gamepad,
            };
            Ok(bindings.prompt(
                action.as_ref(),
                device,
                snapshot.scene.gamepad_labels,
                &|key| snapshot.scene.locale_text(key),
            ))
        })?,
    )
}

impl Module {
    pub(crate) fn handles_input_device(&self) -> bool {
        self.on_input_device_changed.is_some()
    }

    /// `on_input_device_changed(transform, properties, device, host)`,
    /// where `device` is what `host.input_device()` now returns.
    pub(crate) fn invoke_input_device(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        device: InputDevice,
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self
            .on_input_device_changed
            .as_ref()
            .expect("checked input device callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let pose = transform_table(&engine.lua, transform)?;
            engine.profile_callback(
                Profile::InputDevice,
                callback,
                Some(&self.source_hash),
                || callback.call::<()>((&pose, &self.props, device.id(), &self.host)),
            )?;
            Ok(pose)
        };
        let output =
            invoke().map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        read_transform(&output)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }
}

#[cfg(test)]
#[path = "lua_input_device_tests.rs"]
mod tests;
