use super::*;
use crate::physics::vehicle::VehicleInputs;

/// `Object:component("Vehicle")`: throttle, brake and steer, staged and
/// applied at the commit; speed and each wheel's contact, as the last
/// physics step left them.
pub(super) struct VehicleHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
}

#[derive(Clone, Copy)]
enum Input {
    Throttle,
    Brake,
    Steer,
}

impl Input {
    fn name(self) -> &'static str {
        match self {
            Self::Throttle => "throttle",
            Self::Brake => "brake",
            Self::Steer => "steer",
        }
    }

    fn low(self) -> f64 {
        match self {
            Self::Brake => 0.0,
            Self::Throttle | Self::Steer => -1.0,
        }
    }

    fn of(self, inputs: &VehicleInputs) -> f32 {
        match self {
            Self::Throttle => inputs.throttle,
            Self::Brake => inputs.brake,
            Self::Steer => inputs.steer,
        }
    }

    fn staged(self, write: &crate::physics::vehicle::VehicleInputWrite) -> Option<f32> {
        match self {
            Self::Throttle => write.throttle,
            Self::Brake => write.brake,
            Self::Steer => write.steer,
        }
    }
}

impl VehicleHandle {
    fn check(&self, snapshot: &CallbackSnapshot) -> mlua::Result<()> {
        if snapshot.owns(&self.session) {
            Ok(())
        } else {
            Err(mlua::Error::runtime(
                "Vehicle requires a component from the current Play session",
            ))
        }
    }

    fn physics<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> mlua::Result<std::cell::Ref<'a, PhysicsState>> {
        self.check(snapshot)?;
        snapshot
            .physics
            .as_ref()
            .map(|physics| physics.borrow())
            .ok_or_else(|| mlua::Error::runtime("Vehicle is unavailable"))
    }

    fn get(&self, lua: &Lua, input: Input) -> mlua::Result<f64> {
        let snapshot = current_callback(lua)?;
        if let Some(value) = snapshot
            .writes
            .borrow()
            .vehicle_inputs
            .get(&self.id)
            .and_then(|write| input.staged(write))
        {
            return Ok(f64::from(value));
        }
        let inputs = self
            .physics(&snapshot)?
            .vehicle_inputs(&self.id)
            .unwrap_or_default();
        Ok(f64::from(input.of(&inputs)))
    }

    /// Finite values are clamped to the input's range.
    fn set(&self, lua: &Lua, input: Input, value: f64) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.check(&snapshot)?;
        if !value.is_finite() {
            return Err(mlua::Error::runtime(format!(
                "Vehicle {} must be a finite number",
                input.name()
            )));
        }
        let value = value.clamp(input.low(), 1.0) as f32;
        let mut writes = snapshot.writes.borrow_mut();
        let write = writes.vehicle_inputs.entry(self.id.clone()).or_default();
        match input {
            Input::Throttle => write.throttle = Some(value),
            Input::Brake => write.brake = Some(value),
            Input::Steer => write.steer = Some(value),
        }
        snapshot.writes_dirty.set(true);
        Ok(())
    }

    /// `handbrake` or `automatic`, including a value staged this tick.
    fn get_switch(&self, lua: &Lua, automatic: bool) -> mlua::Result<bool> {
        let snapshot = current_callback(lua)?;
        let staged = snapshot
            .writes
            .borrow()
            .vehicle_inputs
            .get(&self.id)
            .and_then(|write| {
                if automatic {
                    write.automatic
                } else {
                    write.handbrake
                }
            });
        if let Some(value) = staged {
            return Ok(value);
        }
        let inputs = self
            .physics(&snapshot)?
            .vehicle_inputs(&self.id)
            .unwrap_or_default();
        Ok(if automatic {
            inputs.automatic
        } else {
            inputs.handbrake
        })
    }

    fn set_switch(&self, lua: &Lua, automatic: bool, value: mlua::Value) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.check(&snapshot)?;
        let mlua::Value::Boolean(value) = value else {
            return Err(mlua::Error::runtime(format!(
                "Vehicle {} must be true or false",
                if automatic { "automatic" } else { "handbrake" }
            )));
        };
        let mut writes = snapshot.writes.borrow_mut();
        let write = writes.vehicle_inputs.entry(self.id.clone()).or_default();
        if automatic {
            write.automatic = Some(value);
        } else {
            write.handbrake = Some(value);
        }
        snapshot.writes_dirty.set(true);
        Ok(())
    }

    /// The gear, including a shift staged this tick; 0 without an Engine.
    fn gear(&self, lua: &Lua) -> mlua::Result<i64> {
        let snapshot = current_callback(lua)?;
        let staged = snapshot
            .writes
            .borrow()
            .vehicle_inputs
            .get(&self.id)
            .and_then(|write| write.shift);
        let physics = self.physics(&snapshot)?;
        let Some(gearbox) = physics.vehicle_gearbox(&self.id) else {
            return Ok(0);
        };
        Ok(i64::from(staged.unwrap_or(gearbox.gear)))
    }

    fn shift(&self, lua: &Lua, gear: mlua::Value) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        let top = self
            .physics(&snapshot)?
            .vehicle_gearbox(&self.id)
            .map(|gearbox| gearbox.engine.top_gear())
            .ok_or_else(|| mlua::Error::runtime("Vehicle has no Engine to shift"))?;
        let wanted = match gear {
            mlua::Value::Integer(gear) => Some(gear),
            mlua::Value::Number(gear) if gear.fract() == 0.0 && gear.abs() < 1e9 => {
                Some(gear as i64)
            }
            _ => None,
        }
        .filter(|gear| (-1..=i64::from(top)).contains(gear));
        let Some(gear) = wanted else {
            return Err(mlua::Error::runtime(format!(
                "Vehicle gear must be a whole number from -1 to {top}"
            )));
        };
        let mut writes = snapshot.writes.borrow_mut();
        let write = writes.vehicle_inputs.entry(self.id.clone()).or_default();
        write.shift = Some(gear as i32);
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for VehicleHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("throttle", |lua, handle| handle.get(lua, Input::Throttle));
        fields.add_field_method_set("throttle", |lua, handle, value: f64| {
            handle.set(lua, Input::Throttle, value)
        });
        fields.add_field_method_get("brake", |lua, handle| handle.get(lua, Input::Brake));
        fields.add_field_method_set("brake", |lua, handle, value: f64| {
            handle.set(lua, Input::Brake, value)
        });
        fields.add_field_method_get("steer", |lua, handle| handle.get(lua, Input::Steer));
        fields.add_field_method_set("steer", |lua, handle, value: f64| {
            handle.set(lua, Input::Steer, value)
        });
        fields.add_field_method_get("speed", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let speed = handle
                .physics(&snapshot)?
                .vehicle_speed(&handle.id)
                .unwrap_or(0.0);
            Ok(speed)
        });
        fields.add_field_method_get("rpm", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let physics = handle.physics(&snapshot)?;
            Ok(physics
                .vehicle_gearbox(&handle.id)
                .map_or(0.0, |gearbox| gearbox.rpm))
        });
        fields.add_field_method_get("gear", |lua, handle| handle.gear(lua));
        fields.add_field_method_get("handbrake", |lua, handle| handle.get_switch(lua, false));
        fields.add_field_method_set("handbrake", |lua, handle, value: mlua::Value| {
            handle.set_switch(lua, false, value)
        });
        fields.add_field_method_get("automatic", |lua, handle| handle.get_switch(lua, true));
        fields.add_field_method_set("automatic", |lua, handle, value: mlua::Value| {
            handle.set_switch(lua, true, value)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("shift", |lua, handle, gear: mlua::Value| {
            handle.shift(lua, gear)
        });
        methods.add_method("wheel", |lua, handle, index: i64| {
            let snapshot = current_callback(lua)?;
            let physics = handle.physics(&snapshot)?;
            let Some((state, rest_length)) = usize::try_from(index)
                .ok()
                .and_then(|index| index.checked_sub(1))
                .and_then(|index| physics.vehicle_wheel(&handle.id, index))
            else {
                return Ok(None);
            };
            let table = lua.create_table()?;
            table.set("grounded", state.grounded)?;
            table.set("compression", (rest_length - state.length).max(0.0))?;
            let ground = state
                .ground
                .and_then(|owner| snapshot.lookup.scene.objects.get(owner))
                .map(|object| {
                    lua.create_userdata(ObjectHandle {
                        session: Rc::downgrade(&snapshot.lookup.session),
                        id: object.id.clone(),
                    })
                })
                .transpose()?;
            table.set("ground", ground)?;
            Ok(Some(table))
        });
    }
}

pub(super) fn component(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
) -> mlua::Result<Option<mlua::AnyUserData>> {
    let object = &snapshot.lookup.scene.objects[owner];
    let requested = id.as_ref().map(LuaString::to_str).transpose()?;
    object
        .components
        .iter()
        .find(|component| {
            requested
                .as_ref()
                .is_none_or(|id| id.as_ref() == component.id)
                && matches!(component.kind, Component::Vehicle(_))
        })
        .map(|component| {
            lua.create_userdata(VehicleHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
            })
        })
        .transpose()
}
