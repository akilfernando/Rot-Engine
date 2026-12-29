//! A Lua Light's Area shape: a rectangle's width and height, a disc's
//! radius, each read as nil on a light without it.
use super::{current_callback, LightHandle};
use mlua::{UserDataFields, UserDataMethods};
use rot_scene::{AreaShape, LightRuntimeOverride};

/// One side of the shape: its Lua name, what the authored shape holds, where
/// a write goes and what the light must be.
struct Side {
    name: &'static str,
    setter: &'static str,
    authored: fn(&AreaShape) -> Option<f32>,
    slot: fn(&mut LightRuntimeOverride) -> &mut Option<f32>,
    range: (f32, f32),
    needs: &'static str,
}

const SIDES: [Side; 3] = [
    Side {
        name: "width",
        setter: "set_width",
        authored: |shape| match *shape {
            AreaShape::Rectangle { width, .. } => Some(width),
            AreaShape::Disc { .. } => None,
        },
        slot: |light| &mut light.width,
        range: rot_scene::AREA_SIZE,
        needs: "a rectangle area Light",
    },
    Side {
        name: "height",
        setter: "set_height",
        authored: |shape| match *shape {
            AreaShape::Rectangle { height, .. } => Some(height),
            AreaShape::Disc { .. } => None,
        },
        slot: |light| &mut light.height,
        range: rot_scene::AREA_SIZE,
        needs: "a rectangle area Light",
    },
    Side {
        name: "radius",
        setter: "set_radius",
        authored: |shape| match *shape {
            AreaShape::Rectangle { .. } => None,
            AreaShape::Disc { radius } => Some(radius),
        },
        slot: |light| &mut light.radius,
        range: rot_scene::AREA_RADIUS,
        needs: "a disc area Light",
    },
];

pub(super) fn add_fields<F: UserDataFields<LightHandle>>(fields: &mut F) {
    for side in &SIDES {
        fields.add_field_method_get(side.name, move |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.index_in(&snapshot)?.and_then(|index| {
                let light = &snapshot.lookup.lights[index];
                let authored = light.authored_shape.as_ref().and_then(side.authored)?;
                let mut set = snapshot.visual_overrides.lights.get(&light.id).cloned();
                Some(
                    set.as_mut()
                        .and_then(|set| *(side.slot)(set))
                        .unwrap_or(authored),
                )
            }))
        });
    }
}

pub(super) fn add_methods<M: UserDataMethods<LightHandle>>(methods: &mut M) {
    for side in &SIDES {
        methods.add_method(side.setter, move |lua, handle, metres: f64| {
            let snapshot = current_callback(lua)?;
            let index = handle.index_in(&snapshot)?.ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "{} requires a Light from the current Play session",
                    side.setter
                ))
            })?;
            let shape = snapshot.lookup.lights[index].authored_shape.as_ref();
            if shape.and_then(side.authored).is_none() {
                return Err(mlua::Error::runtime(format!(
                    "{} requires {}",
                    side.setter, side.needs
                )));
            }
            let (low, high) = side.range;
            if !(f64::from(low)..=f64::from(high)).contains(&metres) {
                return Err(mlua::Error::runtime(format!(
                    "area light {} must be between {low} and {high}",
                    side.name
                )));
            }
            snapshot.writes_dirty.set(true);
            let mut writes = snapshot.writes.borrow_mut();
            let light = writes.lights.entry(handle.id.clone()).or_default();
            *(side.slot)(light) = Some(metres as f32);
            Ok(())
        });
    }
}
