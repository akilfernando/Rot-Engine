use super::*;
use rot_scene::water::Water;
use rot_scene::water_volume::WaterVolume;

/// `Object:component("Water")`: the surface's values, and the height of
/// its waves for floating objects.
pub(super) struct WaterHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl WaterHandle {
    /// The water and its object's row, as the scene had them at callback start.
    fn read<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<(&'a Water, usize)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Water(water) if component.id == self.id => Some((water, owner)),
                    _ => None,
                })
        });
        found
            .flatten()
            .ok_or_else(|| mlua::Error::runtime("Water is unavailable"))
    }

    fn field<T>(lua: &Lua, handle: &Self, read: impl Fn(&Water) -> T) -> mlua::Result<T> {
        let snapshot = current_callback(lua)?;
        Ok(read(handle.read(&snapshot)?.0))
    }
}

impl UserData for WaterHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("size", |lua, handle| {
            let size = Self::field(lua, handle, |water| water.size)?;
            lua.create_sequence_from(size.map(f64::from))
        });
        fields.add_field_method_get("color", |lua, handle| {
            let rgb = Self::field(lua, handle, |water| water.color)?;
            lua.create_sequence_from(rgb.map(f64::from))
        });
        fields.add_field_method_get("deep_color", |lua, handle| {
            let rgb = Self::field(lua, handle, |water| water.deep_color)?;
            lua.create_sequence_from(rgb.map(f64::from))
        });
        fields.add_field_method_get("clarity", |lua, handle| {
            Self::field(lua, handle, |water| water.clarity)
        });
        fields.add_field_method_get("shore_fade", |lua, handle| {
            Self::field(lua, handle, |water| water.shore_fade)
        });
        fields.add_field_method_get("opacity", |lua, handle| {
            Self::field(lua, handle, |water| water.opacity)
        });
        fields.add_field_method_get("smoothness", |lua, handle| {
            Self::field(lua, handle, |water| water.smoothness)
        });
        fields.add_field_method_get("wave_height", |lua, handle| {
            Self::field(lua, handle, |water| water.wave_height)
        });
        fields.add_field_method_get("wave_length", |lua, handle| {
            Self::field(lua, handle, |water| water.wave_length)
        });
        fields.add_field_method_get("wave_speed", |lua, handle| {
            Self::field(lua, handle, |water| water.wave_speed)
        });
        fields.add_field_method_get("direction", |lua, handle| {
            Self::field(lua, handle, |water| water.direction)
        });
        fields.add_field_method_get("foam", |lua, handle| {
            Self::field(lua, handle, |water| water.foam)
        });
        fields.add_field_method_get("foam_color", |lua, handle| {
            let rgb = Self::field(lua, handle, |water| water.foam_color)?;
            lua.create_sequence_from(rgb.map(f64::from))
        });
        fields.add_field_method_get("whitecaps", |lua, handle| {
            Self::field(lua, handle, |water| water.whitecaps)
        });
        fields.add_field_method_get("depth", |lua, handle| {
            Self::field(lua, handle, |water| water.depth)
        });
        fields.add_field_method_get("underwater", |lua, handle| {
            Self::field(lua, handle, |water| water.underwater)
        });
        fields.add_field_method_get("underwater_color", |lua, handle| {
            let rgb = Self::field(lua, handle, |water| water.underwater_color)?;
            lua.create_sequence_from(rgb.map(f64::from))
        });
        fields.add_field_method_get("underwater_visibility", |lua, handle| {
            Self::field(lua, handle, |water| water.underwater_visibility)
        });
        fields.add_field_method_get("underwater_distortion", |lua, handle| {
            Self::field(lua, handle, |water| water.underwater_distortion)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        // The world height of the surface at world `x`, `z` now: the
        // object's height plus the waves the shader draws at `host.time()`.
        methods.add_method("height_at", |lua, handle, (x, z): (f64, f64)| {
            if !x.is_finite() || !z.is_finite() {
                return Err(mlua::Error::runtime("Water:height_at needs finite x and z"));
            }
            let snapshot = current_callback(lua)?;
            let (water, owner) = handle.read(&snapshot)?;
            let rest = snapshot.world_matrices[owner].w_axis.y;
            let time = snapshot.scene.time as f32;
            Ok(rest + f64::from(water.height_at(x as f32, z as f32, time)))
        });
        // Whether a world point is under the waves now, inside the Size and
        // above the Depth. A water that is off holds nothing.
        methods.add_method("contains", |lua, handle, (x, y, z): (f64, f64, f64)| {
            let point = glam::DVec3::new(x, y, z);
            if !point.is_finite() {
                return Err(mlua::Error::runtime(
                    "Water:contains needs finite x, y and z",
                ));
            }
            let snapshot = current_callback(lua)?;
            let (water, owner) = handle.read(&snapshot)?;
            let on = snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .any(|component| component.id == handle.id && component.enabled);
            let mut above = Some(owner);
            let shown = std::iter::from_fn(|| {
                let index = above?;
                above = snapshot.lookup.parents[index];
                Some(snapshot.object_enabled(index))
            })
            .all(|enabled| enabled);
            if !on || !shown {
                return Ok(false);
            }
            let world = snapshot.world_matrices[owner];
            let time = snapshot.scene.time as f32;
            Ok(WaterVolume::new(water, world).is_some_and(|volume| volume.contains(point, time)))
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
                && matches!(component.kind, Component::Water(_))
        })
        .map(|component| {
            lua.create_userdata(WaterHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
