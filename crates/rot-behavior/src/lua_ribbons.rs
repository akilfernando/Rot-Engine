//! `LineRenderer` handles: Play-only point changes, staged as particle
//! commands that commit with the tick.
use super::*;
use crate::particles::{Action, Command, MAX_PARTICLE_COMMANDS};
use rot_scene::ribbon::{valid_point, LineRenderer, MAX_COORDINATE};

pub(super) struct LineHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

/// The authored line a handle names, from the tick-start scene.
fn authored<'a>(
    snapshot: &'a CallbackSnapshot,
    session: &Weak<ObjectSession>,
    owner: &str,
    id: &str,
) -> mlua::Result<&'a LineRenderer> {
    snapshot
        .owns(session)
        .then(|| snapshot.lookup.ids.get(owner))
        .flatten()
        .and_then(|&owner| {
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::LineRenderer(line) if component.id == id => Some(line),
                    _ => None,
                })
        })
        .ok_or_else(|| mlua::Error::runtime("LineRenderer is unavailable"))
}

fn stage(snapshot: &CallbackSnapshot, id: &str, action: Action) -> mlua::Result<()> {
    let mut writes = snapshot.writes.borrow_mut();
    if writes.particles.len() >= MAX_PARTICLE_COMMANDS {
        return Err(mlua::Error::runtime(
            "too many ParticleSystem and LineRenderer commands in this tick",
        ));
    }
    writes.particles.push(Command {
        id: id.to_owned(),
        action,
    });
    snapshot.writes_dirty.set(true);
    Ok(())
}

fn point(value: Value) -> mlua::Result<[f32; 3]> {
    let Value::Table(table) = value else {
        return Err(mlua::Error::runtime(
            "a LineRenderer point is a table {x, y, z}",
        ));
    };
    let axis = |index: i64| match table.raw_get(index)? {
        Value::Number(value) => Ok(value as f32),
        Value::Integer(value) => Ok(value as f32),
        _ => Err(mlua::Error::runtime(
            "a LineRenderer point is three numbers {x, y, z}",
        )),
    };
    let point = [axis(1)?, axis(2)?, axis(3)?];
    if table.raw_len() != 3 {
        return Err(mlua::Error::runtime(
            "a LineRenderer point is three numbers {x, y, z}",
        ));
    }
    if !valid_point(point) {
        return Err(mlua::Error::runtime(format!(
            "LineRenderer point coordinates must be within {MAX_COORDINATE}"
        )));
    }
    Ok(point)
}

impl LineHandle {
    /// Points now: a script's, or the authored ones.
    fn point_count(&self, snapshot: &CallbackSnapshot) -> mlua::Result<usize> {
        let line = authored(snapshot, &self.session, &self.owner, &self.id)?;
        Ok(snapshot
            .ribbon_states
            .as_ref()
            .and_then(|states| states.line_points.get(&self.id).copied())
            .unwrap_or(line.points.len()))
    }
}

impl UserData for LineHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("point_count", |lua, handle| {
            let snapshot = current_callback(lua)?;
            handle.point_count(&snapshot)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_points", |lua, handle, points: Table| {
            let snapshot = current_callback(lua)?;
            authored(&snapshot, &handle.session, &handle.owner, &handle.id)?;
            let count = points.raw_len();
            if !LineRenderer::POINTS.contains(&count) {
                return Err(mlua::Error::runtime(
                    "LineRenderer:set_points needs 2 to 256 points",
                ));
            }
            let points = (1..=count)
                .map(|index| point(points.raw_get(index)?))
                .collect::<mlua::Result<Vec<_>>>()?;
            stage(&snapshot, &handle.id, Action::LinePoints(points))
        });
        methods.add_method("set_point", |lua, handle, (index, value): (i64, Value)| {
            let snapshot = current_callback(lua)?;
            let count = handle.point_count(&snapshot)?;
            let Some(index) = usize::try_from(index)
                .ok()
                .filter(|index| (1..=count).contains(index))
            else {
                return Err(mlua::Error::runtime(format!(
                    "LineRenderer:set_point index must be between 1 and {count}"
                )));
            };
            let point = point(value)?;
            stage(&snapshot, &handle.id, Action::LinePoint(index - 1, point))
        });
    }
}

pub(super) fn line(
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
                && matches!(component.kind, Component::LineRenderer(_))
        })
        .map(|component| {
            lua.create_userdata(LineHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
