//! `object:component("UiRect")`: a Rect Transform's position, size and
//! opacity during Play.
//!
//! `position` is the centre's offset from the anchors and `size` the width
//! and height beyond the anchors, in Canvas reference units: on an axis
//! whose anchors meet these are the Inspector's Pos and Width or Height.
use super::*;
use rot_scene::game_ui::UiRect;

pub(in crate::lua_component) struct UiRectHandle(pub(super) UiHandle);

/// Which value a call changes.
#[derive(Clone, Copy)]
enum Animated {
    Position,
    Size,
    Opacity,
}

impl UiRectHandle {
    fn rect<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<&'a UiRect> {
        match self.0.kind(snapshot) {
            Some(Component::UiRect(rect)) => Ok(rect),
            _ => Err(mlua::Error::runtime("Rect Transform is unavailable")),
        }
    }

    /// A value staged in this callback, else the Play value.
    fn current<T>(
        &self,
        snapshot: &CallbackSnapshot,
        field: impl Fn(&UiOverride) -> Option<T>,
    ) -> Option<T> {
        let staged = snapshot.writes.borrow();
        staged.ui.get(&self.0.id).and_then(&field).or_else(|| {
            snapshot
                .visual_overrides
                .ui
                .get(&self.0.id)
                .and_then(&field)
        })
    }

    /// What a value shows now, as two numbers (opacity uses the first).
    fn shown(&self, snapshot: &CallbackSnapshot, what: Animated) -> mlua::Result<[f32; 2]> {
        let rect = self.rect(snapshot)?;
        Ok(match what {
            Animated::Position => self
                .current(snapshot, |entry| entry.anchored)
                .unwrap_or_else(|| rect.position()),
            Animated::Size => self
                .current(snapshot, |entry| entry.size)
                .unwrap_or_else(|| rect.size()),
            Animated::Opacity => [
                self.current(snapshot, |entry| entry.opacity)
                    .unwrap_or(rect.opacity),
                0.0,
            ],
        })
    }

    /// Set a value now.
    fn set(&self, lua: &Lua, what: Animated, value: [f32; 2]) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.rect(&snapshot)?;
        self.0.change(&snapshot, |entry| write(entry, what, value));
        Ok(())
    }
}

fn write(entry: &mut UiOverride, what: Animated, value: [f32; 2]) {
    match what {
        Animated::Position => entry.anchored = Some(value),
        Animated::Size => entry.size = Some(value),
        Animated::Opacity => entry.opacity = Some(value[0]),
    }
}

/// Two finite numbers within the Rect Transform's range.
fn pair(name: &str, x: f64, y: f64) -> mlua::Result<[f32; 2]> {
    if [x, y]
        .iter()
        .all(|value| value.is_finite() && (-1.0e6..=1.0e6).contains(value))
    {
        Ok([x as f32, y as f32])
    } else {
        Err(mlua::Error::runtime(format!(
            "{name} takes two finite numbers from -1000000 to 1000000"
        )))
    }
}

fn opacity(value: f64) -> mlua::Result<[f32; 2]> {
    if (0.0..=1.0).contains(&value) {
        Ok([value as f32, 0.0])
    } else {
        Err(mlua::Error::runtime("UI opacity must be between 0 and 1"))
    }
}

fn point(lua: &Lua, [x, y]: [f32; 2]) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.set("x", f64::from(x))?;
    table.set("y", f64::from(y))?;
    Ok(table)
}

impl UserData for UiRectHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("position", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let value = handle.shown(&snapshot, Animated::Position)?;
            drop(snapshot);
            point(lua, value)
        });
        fields.add_field_method_get("size", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let value = handle.shown(&snapshot, Animated::Size)?;
            drop(snapshot);
            point(lua, value)
        });
        fields.add_field_method_get("opacity", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(f64::from(handle.shown(&snapshot, Animated::Opacity)?[0]))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_position", |lua, handle, (x, y): (f64, f64)| {
            handle.set(lua, Animated::Position, pair("set_position", x, y)?)
        });
        methods.add_method("set_size", |lua, handle, (width, height): (f64, f64)| {
            handle.set(lua, Animated::Size, pair("set_size", width, height)?)
        });
        methods.add_method("set_opacity", |lua, handle, value: f64| {
            handle.set(lua, Animated::Opacity, opacity(value)?)
        });
    }
}
