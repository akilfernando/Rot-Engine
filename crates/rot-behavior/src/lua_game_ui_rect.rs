//! `object:component("UiRect")`: a Rect Transform's position, size and
//! opacity during Play, set at once or over time, and what it follows and
//! whether it clips its children.
//!
//! `position` is the centre's offset from the anchors and `size` the width
//! and height beyond the anchors, in Canvas reference units: on an axis
//! whose anchors meet these are the Inspector's Pos and Width or Height.
//! Timed changes advance with the fixed tick (see `ui_tween.rs`).
use super::*;
use rot_scene::game_ui::follow::{UiFollow, MAX_FOLLOW_OFFSET};
use rot_scene::game_ui::{UiRect, UiTween, UiTweens, MAX_UI_TWEENS, MAX_UI_TWEEN_SECONDS};
use rot_scene::timeline::TimelineEase;

pub(in crate::lua_component) struct UiRectHandle(pub(super) UiHandle);

/// Which value a timed change moves.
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

    /// Set a value now and stop any timed change of it.
    fn set(&self, lua: &Lua, what: Animated, value: [f32; 2]) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.rect(&snapshot)?;
        let mut tweens = self
            .current(&snapshot, |entry| entry.tweens)
            .unwrap_or_default();
        let running = slot(&mut tweens, what).is_some();
        *slot(&mut tweens, what) = None;
        self.0.change(&snapshot, |entry| {
            write(entry, what, value);
            if running {
                entry.tweens = Some(tweens);
            }
        });
        Ok(())
    }

    /// Start a timed change from what shows now, replacing one of the same
    /// value. 0 seconds sets it at once.
    fn animate(
        &self,
        lua: &Lua,
        what: Animated,
        to: [f32; 2],
        seconds: f64,
        ease: Option<LuaString>,
    ) -> mlua::Result<()> {
        if !seconds.is_finite() || !(0.0..=f64::from(MAX_UI_TWEEN_SECONDS)).contains(&seconds) {
            return Err(mlua::Error::runtime(format!(
                "A timed UI change takes 0 to {MAX_UI_TWEEN_SECONDS} seconds"
            )));
        }
        let ease = match ease.as_ref().map(LuaString::to_str).transpose()?.as_deref() {
            None | Some("linear") => TimelineEase::Linear,
            Some("smooth") => TimelineEase::Smooth,
            Some("step") => TimelineEase::Step,
            Some(other) => {
                return Err(mlua::Error::runtime(format!(
                    "Unknown ease {other}: use linear, smooth or step"
                )))
            }
        };
        if seconds == 0.0 {
            return self.set(lua, what, to);
        }
        let snapshot = current_callback(lua)?;
        let from = self.shown(&snapshot, what)?;
        let mut tweens = self
            .current(&snapshot, |entry| entry.tweens)
            .unwrap_or_default();
        if slot(&mut tweens, what).is_none() && running_tweens(&snapshot) >= MAX_UI_TWEENS {
            return Err(mlua::Error::runtime(format!(
                "Too many timed UI changes: at most {MAX_UI_TWEENS} run at once"
            )));
        }
        *slot(&mut tweens, what) = Some(UiTween {
            from,
            to,
            seconds: seconds as f32,
            elapsed: 0.0,
            ease,
        });
        self.0
            .change(&snapshot, |entry| entry.tweens = Some(tweens));
        Ok(())
    }
}

/// The object a script asks to follow: live, or staged by this callback.
fn followed(lua: &Lua, object: &Value) -> mlua::Result<String> {
    let snapshot = current_callback(lua)?;
    let handle = match object {
        Value::UserData(object) => object.borrow::<ObjectHandle>().ok(),
        _ => None,
    };
    handle
        .filter(|handle| {
            handle.index_in(&snapshot).is_some()
                || snapshot.owns(&handle.session)
                    && snapshot.topology.borrow().is_pending(&handle.id)
        })
        .map(|handle| handle.id.clone())
        .ok_or_else(|| mlua::Error::runtime("set_follow requires an Object from this Play session"))
}

/// A followed point's offset: three finite numbers, or none for zero.
fn follow_offset(offset: Option<Table>) -> mlua::Result<[f32; 3]> {
    let Some(offset) = offset else {
        return Ok([0.0; 3]);
    };
    read_vec3_fast(&offset)
        .ok()
        .filter(|offset| offset.iter().all(|value| value.abs() <= MAX_FOLLOW_OFFSET))
        .ok_or_else(|| {
            mlua::Error::runtime(
                "set_follow takes an offset of three numbers from -1000000 to 1000000",
            )
        })
}

fn slot(tweens: &mut UiTweens, what: Animated) -> &mut Option<UiTween> {
    match what {
        Animated::Position => &mut tweens.position,
        Animated::Size => &mut tweens.size,
        Animated::Opacity => &mut tweens.opacity,
    }
}

fn write(entry: &mut UiOverride, what: Animated, value: [f32; 2]) {
    match what {
        Animated::Position => entry.anchored = Some(value),
        Animated::Size => entry.size = Some(value),
        Animated::Opacity => entry.opacity = Some(value[0]),
    }
}

/// Timed changes running now, counting this tick's staged ones in place of
/// the committed ones of the same Rect Transform.
fn running_tweens(snapshot: &CallbackSnapshot) -> usize {
    let staged = snapshot.writes.borrow();
    let staged_tweens = |id: &str| staged.ui.get(id).and_then(|entry| entry.tweens);
    let committed: usize = snapshot
        .visual_overrides
        .ui
        .iter()
        .map(|(id, entry)| {
            staged_tweens(id)
                .or(entry.tweens)
                .map_or(0, |tweens| tweens.running())
        })
        .sum();
    let added: usize = staged
        .ui
        .iter()
        .filter(|(id, _)| !snapshot.visual_overrides.ui.contains_key(*id))
        .filter_map(|(_, entry)| entry.tweens)
        .map(|tweens| tweens.running())
        .sum();
    committed + added
}

/// Two finite numbers within the Rect Transform's range.
fn pair(name: &str, x: f64, y: f64, low: f64) -> mlua::Result<[f32; 2]> {
    if [x, y]
        .iter()
        .all(|value| value.is_finite() && (low..=1.0e6).contains(value))
    {
        Ok([x as f32, y as f32])
    } else {
        Err(mlua::Error::runtime(format!(
            "{name} takes two finite numbers from {low} to 1000000"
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
        fields.add_field_method_get("clip_children", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let authored = handle.rect(&snapshot)?.clip_children;
            Ok(handle
                .current(&snapshot, |entry| entry.clip_children)
                .unwrap_or(authored))
        });
        // One number at a time, as a Timeline keys them.
        for (name, what, axis) in [
            ("x", Animated::Position, 0),
            ("y", Animated::Position, 1),
            ("width", Animated::Size, 0),
            ("height", Animated::Size, 1),
        ] {
            fields.add_field_method_get(name, move |lua, handle| {
                let snapshot = current_callback(lua)?;
                Ok(f64::from(handle.shown(&snapshot, what)?[axis]))
            });
        }
        for (name, what) in [
            ("moving", Animated::Position),
            ("resizing", Animated::Size),
            ("fading", Animated::Opacity),
        ] {
            fields.add_field_method_get(name, move |lua, handle| {
                let snapshot = current_callback(lua)?;
                handle.rect(&snapshot)?;
                let mut tweens = handle
                    .current(&snapshot, |entry| entry.tweens)
                    .unwrap_or_default();
                Ok(slot(&mut tweens, what).is_some())
            });
        }
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_position", |lua, handle, (x, y): (f64, f64)| {
            let value = pair("set_position", x, y, -1.0e6)?;
            handle.set(lua, Animated::Position, value)
        });
        methods.add_method("set_size", |lua, handle, (width, height): (f64, f64)| {
            let value = pair("set_size", width, height, -1.0e6)?;
            handle.set(lua, Animated::Size, value)
        });
        methods.add_method("set_opacity", |lua, handle, value: f64| {
            handle.set(lua, Animated::Opacity, opacity(value)?)
        });
        methods.add_method("set_clip_children", |lua, handle, clip: bool| {
            let snapshot = current_callback(lua)?;
            handle.rect(&snapshot)?;
            handle
                .0
                .change(&snapshot, |entry| entry.clip_children = Some(clip));
            Ok(())
        });
        methods.add_method(
            "set_follow",
            |lua, handle, (object, offset): (Value, Option<Table>)| {
                let object = followed(lua, &object)?;
                let offset = follow_offset(offset)?;
                let snapshot = current_callback(lua)?;
                // Hide Behind Camera stays as the Inspector has it.
                let hide = handle
                    .rect(&snapshot)?
                    .follow
                    .as_ref()
                    .is_none_or(|follow| follow.hide_behind_camera);
                let follow = UiFollow {
                    object,
                    offset,
                    hide_behind_camera: hide,
                };
                handle
                    .0
                    .change(&snapshot, |entry| entry.follow = Some(Some(follow)));
                Ok(())
            },
        );
        methods.add_method("clear_follow", |lua, handle, ()| {
            let snapshot = current_callback(lua)?;
            handle.rect(&snapshot)?;
            handle
                .0
                .change(&snapshot, |entry| entry.follow = Some(None));
            Ok(())
        });
        for (name, what, axis) in [
            ("set_x", Animated::Position, 0),
            ("set_y", Animated::Position, 1),
            ("set_width", Animated::Size, 0),
            ("set_height", Animated::Size, 1),
        ] {
            methods.add_method(name, move |lua, handle, value: f64| {
                let mut pair = {
                    let snapshot = current_callback(lua)?;
                    handle.shown(&snapshot, what)?
                };
                if !value.is_finite() || !(-1.0e6..=1.0e6).contains(&value) {
                    return Err(mlua::Error::runtime(format!(
                        "{name} takes a number from -1000000 to 1000000"
                    )));
                }
                pair[axis] = value as f32;
                handle.set(lua, what, pair)
            });
        }
        methods.add_method(
            "move_to",
            |lua, handle, (x, y, seconds, ease): (f64, f64, f64, Option<LuaString>)| {
                let to = pair("move_to", x, y, -1.0e6)?;
                handle.animate(lua, Animated::Position, to, seconds, ease)
            },
        );
        methods.add_method(
            "resize_to",
            |lua, handle, (width, height, seconds, ease): (f64, f64, f64, Option<LuaString>)| {
                let to = pair("resize_to", width, height, -1.0e6)?;
                handle.animate(lua, Animated::Size, to, seconds, ease)
            },
        );
        methods.add_method(
            "fade_to",
            |lua, handle, (value, seconds, ease): (f64, f64, Option<LuaString>)| {
                handle.animate(lua, Animated::Opacity, opacity(value)?, seconds, ease)
            },
        );
    }
}
