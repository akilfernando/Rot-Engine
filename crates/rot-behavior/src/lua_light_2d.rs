use super::*;
use rot_scene::light_2d::{Light2d, Light2dRuntimeOverride};

/// `Object:component("Light2D")`: switch a light on and off and change its
/// brightness, colour and reach for this Play. Changes show when the tick
/// commits.
pub(super) struct Light2dHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

/// What a light shows now.
struct Now {
    enabled: bool,
    intensity: f32,
    color: [f32; 3],
    outer_radius: f32,
}

impl Light2dHandle {
    /// What this tick staged, then what this Play set, then the scene's.
    fn current(&self, snapshot: &CallbackSnapshot) -> mlua::Result<Now> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Light2d(light) if component.id == self.id => Some(Now {
                        enabled: component.enabled,
                        intensity: light.intensity,
                        color: light.color,
                        outer_radius: light.outer_radius,
                    }),
                    _ => None,
                })
        });
        let mut now = found.flatten().ok_or_else(|| {
            component_edits::unavailable(
                snapshot,
                self,
                "Light2D requires a light from the current Play session",
            )
        })?;
        let writes = snapshot.writes.borrow();
        for set in [
            snapshot.visual_overrides.lights_2d.get(&self.id),
            writes.lights_2d.get(&self.id),
        ]
        .into_iter()
        .flatten()
        {
            now = Now {
                enabled: set.enabled.unwrap_or(now.enabled),
                intensity: set.intensity.unwrap_or(now.intensity),
                color: set.color.unwrap_or(now.color),
                outer_radius: set.outer_radius.unwrap_or(now.outer_radius),
            };
        }
        Ok(now)
    }

    fn stage(
        &self,
        lua: &Lua,
        change: impl FnOnce(&mut Light2dRuntimeOverride),
    ) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.current(&snapshot)?;
        change(
            snapshot
                .writes
                .borrow_mut()
                .lights_2d
                .entry(self.id.clone())
                .or_default(),
        );
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for Light2dHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("enabled", |lua, handle| {
            Ok(handle.current(&*current_callback(lua)?)?.enabled)
        });
        fields.add_field_method_get("intensity", |lua, handle| {
            Ok(f64::from(
                handle.current(&*current_callback(lua)?)?.intensity,
            ))
        });
        fields.add_field_method_get("color", |lua, handle| {
            let color = handle.current(&*current_callback(lua)?)?.color;
            lua.create_sequence_from(color.map(f64::from))
        });
        fields.add_field_method_get("outer_radius", |lua, handle| {
            Ok(f64::from(
                handle.current(&*current_callback(lua)?)?.outer_radius,
            ))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_enabled", |lua, handle, on: bool| {
            handle.stage(lua, |set| set.enabled = Some(on))
        });
        methods.add_method("set_intensity", |lua, handle, intensity: f64| {
            let most = f64::from(*Light2d::INTENSITY.end());
            if !(0.0..=most).contains(&intensity) {
                return Err(mlua::Error::runtime(format!(
                    "Light2D:set_intensity requires a number from 0 to {most}"
                )));
            }
            handle.stage(lua, |set| set.intensity = Some(intensity as f32))
        });
        methods.add_method("set_color", |lua, handle, color: Table| {
            let color = read_color3(&color)?;
            handle.stage(lua, |set| set.color = Some(color))
        });
        methods.add_method("set_outer_radius", |lua, handle, radius: f64| {
            let radius = radius as f32;
            if !Light2d::OUTER_RADIUS.contains(&radius) {
                return Err(mlua::Error::runtime(
                    "Light2D:set_outer_radius requires a number from 0.01 to 10000",
                ));
            }
            handle.stage(lua, |set| set.outer_radius = Some(radius))
        });
    }
}
