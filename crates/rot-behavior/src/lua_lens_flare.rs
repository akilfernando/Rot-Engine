use super::*;
use rot_scene::lens_flare::{FlareRuntimeOverride, LensFlare};

/// `Object:component("LensFlare")`: switch a flare on and off and change how
/// bright it is for this Play. Changes show when the tick commits.
pub(super) struct LensFlareHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl LensFlareHandle {
    /// Whether the flare is on and its intensity now: what this tick staged,
    /// then what this Play set, then the scene's.
    fn current(&self, snapshot: &CallbackSnapshot) -> mlua::Result<(bool, f32)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::LensFlare(flare) if component.id == self.id => {
                        Some((component.enabled, flare.intensity))
                    }
                    _ => None,
                })
        });
        let mut now = found.flatten().ok_or_else(|| {
            component_edits::unavailable(
                snapshot,
                self,
                "LensFlare requires a flare from the current Play session",
            )
        })?;
        let writes = snapshot.writes.borrow();
        for set in [
            snapshot.visual_overrides.flares.get(&self.id),
            writes.flares.get(&self.id),
        ]
        .into_iter()
        .flatten()
        {
            now = (set.enabled.unwrap_or(now.0), set.intensity.unwrap_or(now.1));
        }
        Ok(now)
    }

    fn stage(&self, lua: &Lua, change: impl FnOnce(&mut FlareRuntimeOverride)) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.current(&snapshot)?;
        change(
            snapshot
                .writes
                .borrow_mut()
                .flares
                .entry(self.id.clone())
                .or_default(),
        );
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for LensFlareHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("enabled", |lua, handle| {
            Ok(handle.current(&*current_callback(lua)?)?.0)
        });
        fields.add_field_method_get("intensity", |lua, handle| {
            Ok(f64::from(handle.current(&*current_callback(lua)?)?.1))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_enabled", |lua, handle, on: bool| {
            handle.stage(lua, |set| set.enabled = Some(on))
        });
        methods.add_method("set_intensity", |lua, handle, intensity: f64| {
            let most = f64::from(*LensFlare::INTENSITY.end());
            if !(0.0..=most).contains(&intensity) {
                return Err(mlua::Error::runtime(format!(
                    "LensFlare:set_intensity requires a number from 0 to {most}"
                )));
            }
            handle.stage(lua, |set| set.intensity = Some(intensity as f32))
        });
    }
}
