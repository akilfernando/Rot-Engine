//! `LineRenderer` and `TrailRenderer` handles: Play-only changes, staged as
//! particle commands that commit with the tick.
use super::*;
use crate::net_share::Limit;
use crate::particles::{Action, Command, MAX_PARTICLE_COMMANDS};
use rot_scene::ribbon::{valid_point, LineRenderer, RibbonChange, TrailRenderer, MAX_COORDINATE};

pub(super) struct LineHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

pub(super) struct TrailHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

/// The authored component a handle names, from the tick-start scene.
fn find<'a, T>(
    snapshot: &'a CallbackSnapshot,
    session: &Weak<ObjectSession>,
    owner: &str,
    id: &str,
    pick: fn(&Component) -> Option<&T>,
    name: &str,
) -> mlua::Result<&'a T> {
    snapshot
        .owns(session)
        .then(|| snapshot.lookup.ids.get(owner))
        .flatten()
        .and_then(|&owner| {
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .filter(|component| component.id == id)
                .find_map(|component| pick(&component.kind))
        })
        .ok_or_else(|| {
            component_edits::missing(snapshot, session, owner, id, name)
                .unwrap_or_else(|| mlua::Error::runtime(format!("{name} is unavailable")))
        })
}

fn as_line(component: &Component) -> Option<&LineRenderer> {
    match component {
        Component::LineRenderer(line) => Some(line),
        _ => None,
    }
}

fn as_trail(component: &Component) -> Option<&TrailRenderer> {
    match component {
        Component::TrailRenderer(trail) => Some(trail),
        _ => None,
    }
}

/// The authored line a handle names, from the tick-start scene.
fn authored<'a>(
    snapshot: &'a CallbackSnapshot,
    session: &Weak<ObjectSession>,
    owner: &str,
    id: &str,
) -> mlua::Result<&'a LineRenderer> {
    find(snapshot, session, owner, id, as_line, "LineRenderer")
}

fn stage(snapshot: &CallbackSnapshot, id: &str, action: Action) -> mlua::Result<()> {
    let mut writes = snapshot.writes.borrow_mut();
    if snapshot
        .shares
        .used(Limit::Particles, writes.particles.len())
        >= MAX_PARTICLE_COMMANDS
    {
        return Err(mlua::Error::runtime(
            "too many ParticleSystem, LineRenderer and TrailRenderer commands in this tick",
        ));
    }
    snapshot.shares.note(Limit::Particles, 1);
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

/// What both handles share: how a script changes the ribbon's look.
trait Handle: 'static {
    const NAME: &'static str;
    fn id(&self) -> &str;
    /// An error unless the component is there in this Play.
    fn check(&self, snapshot: &CallbackSnapshot) -> mlua::Result<()>;

    /// The look as it was when the callback began.
    fn change(&self, snapshot: &CallbackSnapshot) -> mlua::Result<RibbonChange> {
        self.check(snapshot)?;
        Ok(snapshot
            .ribbon_states
            .as_ref()
            .and_then(|states| states.changes.get(self.id()).copied())
            .unwrap_or_default())
    }

    /// The alpha a color without one keeps: the last this callback set, or
    /// what it was when the callback began.
    fn alpha(&self, snapshot: &CallbackSnapshot) -> mlua::Result<f32> {
        let before = self.change(snapshot)?.color[3];
        let writes = snapshot.writes.borrow();
        let staged = writes
            .particles
            .iter()
            .rev()
            .find_map(|command| match command.action {
                Action::RibbonColor(color) if command.id == self.id() => Some(color[3]),
                _ => None,
            });
        Ok(staged.unwrap_or(before))
    }
}

impl Handle for LineHandle {
    const NAME: &'static str = "LineRenderer";
    fn id(&self) -> &str {
        &self.id
    }
    fn check(&self, snapshot: &CallbackSnapshot) -> mlua::Result<()> {
        authored(snapshot, &self.session, &self.owner, &self.id).map(|_| ())
    }
}

impl Handle for TrailHandle {
    const NAME: &'static str = "TrailRenderer";
    fn id(&self) -> &str {
        &self.id
    }
    fn check(&self, snapshot: &CallbackSnapshot) -> mlua::Result<()> {
        let (session, name) = (&self.session, Self::NAME);
        find(snapshot, session, &self.owner, &self.id, as_trail, name).map(|_| ())
    }
}

fn look_fields<T: Handle, F: UserDataFields<T>>(fields: &mut F) {
    fields.add_field_method_get("width_scale", |lua, handle| {
        let snapshot = current_callback(lua)?;
        Ok(handle.change(&snapshot)?.width_scale)
    });
    fields.add_field_method_get("color", |lua, handle| {
        let snapshot = current_callback(lua)?;
        let color = handle.change(&snapshot)?.color;
        lua.create_sequence_from(color.map(f64::from))
    });
    fields.add_field_method_get("texture_offset", |lua, handle| {
        let snapshot = current_callback(lua)?;
        Ok(handle.change(&snapshot)?.texture_offset)
    });
}

fn look_methods<T: Handle, M: UserDataMethods<T>>(methods: &mut M) {
    methods.add_method("set_width_scale", |lua, handle, scale: f32| {
        let snapshot = current_callback(lua)?;
        handle.check(&snapshot)?;
        let range = RibbonChange::WIDTH_SCALE;
        if !range.contains(&scale) {
            return Err(mlua::Error::runtime(format!(
                "{}:set_width_scale needs a number between {} and {}",
                T::NAME,
                range.start(),
                range.end()
            )));
        }
        stage(&snapshot, handle.id(), Action::RibbonWidth(scale))
    });
    methods.add_method("set_color", |lua, handle, color: Table| {
        let snapshot = current_callback(lua)?;
        let alpha = handle.alpha(&snapshot)?;
        let color = read_color4(&color, "set_color", alpha)?;
        stage(&snapshot, handle.id(), Action::RibbonColor(color))
    });
    methods.add_method("set_texture_offset", |lua, handle, offset: f64| {
        let snapshot = current_callback(lua)?;
        handle.check(&snapshot)?;
        if !offset.is_finite() {
            return Err(mlua::Error::runtime(format!(
                "{}:set_texture_offset needs a finite number",
                T::NAME
            )));
        }
        stage(&snapshot, handle.id(), Action::RibbonOffset(offset))
    });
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
        look_fields(fields);
        fields.add_field_method_get("point_count", |lua, handle| {
            let snapshot = current_callback(lua)?;
            handle.point_count(&snapshot)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        look_methods(methods);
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

impl UserData for TrailHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        look_fields(fields);
        fields.add_field_method_get("emitting", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let trail = find(
                &snapshot,
                &handle.session,
                &handle.owner,
                &handle.id,
                as_trail,
                "TrailRenderer",
            )?;
            Ok(snapshot
                .ribbon_states
                .as_ref()
                .and_then(|states| states.trail_emitting.get(&handle.id).copied())
                .unwrap_or(trail.emitting))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        look_methods(methods);
        methods.add_method("set_emitting", |lua, handle, emitting: bool| {
            let snapshot = current_callback(lua)?;
            handle.check(&snapshot)?;
            stage(&snapshot, &handle.id, Action::TrailEmitting(emitting))
        });
        methods.add_method("clear", |lua, handle, ()| {
            let snapshot = current_callback(lua)?;
            handle.check(&snapshot)?;
            stage(&snapshot, &handle.id, Action::TrailClear)
        });
    }
}

/// The first Line Renderer on the object, or the one with `id`.
pub(super) fn line(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
) -> mlua::Result<Option<mlua::AnyUserData>> {
    handle(lua, snapshot, owner, id, |component| {
        matches!(component, Component::LineRenderer(_))
    })?
    .map(|(session, id, owner)| lua.create_userdata(LineHandle { session, id, owner }))
    .transpose()
}

/// The first Trail Renderer on the object, or the one with `id`.
pub(super) fn trail(
    lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
) -> mlua::Result<Option<mlua::AnyUserData>> {
    handle(lua, snapshot, owner, id, |component| {
        matches!(component, Component::TrailRenderer(_))
    })?
    .map(|(session, id, owner)| lua.create_userdata(TrailHandle { session, id, owner }))
    .transpose()
}

type Named = (Weak<ObjectSession>, String, String);

fn handle(
    _lua: &Lua,
    snapshot: &CallbackSnapshot,
    owner: usize,
    id: Option<LuaString>,
    kind: fn(&Component) -> bool,
) -> mlua::Result<Option<Named>> {
    let object = &snapshot.lookup.scene.objects[owner];
    let requested = id.as_ref().map(LuaString::to_str).transpose()?;
    Ok(object
        .components
        .iter()
        .find(|component| {
            requested
                .as_ref()
                .is_none_or(|id| id.as_ref() == component.id)
                && kind(&component.kind)
        })
        .map(|component| {
            (
                Rc::downgrade(&snapshot.lookup.session),
                component.id.clone(),
                object.id.clone(),
            )
        }))
}
