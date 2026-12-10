//! A curve script property as Lua sees it: `props.jump:evaluate(t)` and
//! `props.jump.duration`. It holds its own copy of the keys and needs no
//! session, so a script may keep it after the callback.

use mlua::{UserData, UserDataFields, UserDataMethods};
use rot_scene::Curve;

pub(crate) struct CurveHandle(pub(crate) Curve);

impl UserData for CurveHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("duration", |_, curve| Ok(curve.0.duration()));
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("evaluate", |_, curve, time: f64| Ok(curve.0.evaluate(time)));
    }
}
