use super::*;
use glam::DVec3;
use rot_scene::camera_path::CameraPath;
use rot_scene::path::{Path, PathTable};

/// `Object:component("Path")`: the line through the object's child
/// objects, measured in world units as the tick began. Positions and
/// directions come back as `{x, y, z}` sequences.
pub(super) struct PathHandle {
    session: Weak<ObjectSession>,
    id: String,
    owner: String,
}

impl PathHandle {
    /// The path's options and owner as the scene had them at callback start.
    fn read(&self, snapshot: &CallbackSnapshot) -> mlua::Result<(usize, Path)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Path(path) if component.id == self.id => Some((owner, *path)),
                    _ => None,
                })
        });
        found.flatten().ok_or_else(|| {
            mlua::Error::runtime("Path requires a path from the current Play session")
        })
    }

    /// The measured path, or `None` with fewer than two points.
    fn table(&self, snapshot: &CallbackSnapshot) -> mlua::Result<(usize, Option<Arc<PathTable>>)> {
        let (owner, path) = self.read(snapshot)?;
        let points = points(snapshot, owner);
        let cache = Arc::clone(
            snapshot
                .lookup
                .path_caches
                .borrow_mut()
                .entry(self.id.clone())
                .or_default(),
        );
        let table = cache.table_of(
            points
                .iter()
                .map(|&index| snapshot.world_matrices[index].w_axis.truncate()),
            path,
        );
        Ok((points.len(), table))
    }
}

/// The enabled direct children of a Path's object, in Hierarchy order.
fn points(snapshot: &CallbackSnapshot, owner: usize) -> Vec<usize> {
    let objects = &snapshot.lookup.scene.objects;
    snapshot.lookup.children[owner]
        .iter()
        .copied()
        .filter(|&child| objects[child].enabled)
        .collect()
}

fn distance_arg(value: f64, name: &str) -> mlua::Result<f64> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(mlua::Error::runtime(format!(
            "Path:{name} requires a finite distance"
        )))
    }
}

fn vector(lua: &Lua, value: DVec3) -> mlua::Result<Value> {
    Ok(Value::Table(lua.create_sequence_from(value.to_array())?))
}

impl UserData for PathHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("length", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle
                .table(&snapshot)?
                .1
                .map_or(0.0, |table| table.length()))
        });
        fields.add_field_method_get("point_count", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let (owner, _) = handle.read(&snapshot)?;
            Ok(points(&snapshot, owner).len())
        });
        fields.add_field_method_get("smooth", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.read(&snapshot)?.1.smooth)
        });
        fields.add_field_method_get("closed", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.read(&snapshot)?.1.closed)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("position_at", |lua, handle, distance: f64| {
            let distance = distance_arg(distance, "position_at")?;
            let snapshot = current_callback(lua)?;
            match handle.table(&snapshot)?.1 {
                Some(table) => vector(lua, table.position_at(distance)),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("direction_at", |lua, handle, distance: f64| {
            let distance = distance_arg(distance, "direction_at")?;
            let snapshot = current_callback(lua)?;
            match handle.table(&snapshot)?.1 {
                Some(table) => vector(lua, table.direction_at(distance)),
                None => Ok(Value::Nil),
            }
        });
        methods.add_method("nearest_distance", |lua, handle, point: Table| {
            let point = DVec3::from_array(read_physics_vec3(&point, "Path:nearest_distance")?);
            let snapshot = current_callback(lua)?;
            Ok(handle.table(&snapshot)?.1.map(|table| table.nearest(point)))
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
                && matches!(component.kind, Component::Path(_))
        })
        .map(|component| {
            lua.create_userdata(PathHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}

/// A camera's Path part as the scene had it at callback start.
fn camera_path<'a>(snapshot: &'a CallbackSnapshot, id: &str) -> Option<&'a CameraPath> {
    let slot = &snapshot.lookup.cameras[*snapshot.lookup.camera_indices.get(id)?];
    snapshot.lookup.scene.objects[slot.owner]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Camera {
                view: rot_scene::component_scene::CameraView::Transform(lens),
                ..
            } if component.id == id => lens.path(),
            _ => None,
        })
}

/// `Camera.path_position`: Position along its Path, as set this Play or
/// authored; `nil` for a camera without a Path part.
pub(super) fn add_camera_fields<F: UserDataFields<CameraHandle>>(fields: &mut F) {
    fields.add_field_method_get("path_position", |lua, handle| {
        let snapshot = current_callback(lua)?;
        if !snapshot.owns(&handle.session) {
            return Ok(None);
        }
        let staged = snapshot
            .writes
            .borrow()
            .cameras
            .lenses
            .get(&handle.id)
            .and_then(|lens| lens.path_position);
        let set = snapshot
            .visual_overrides
            .camera_lenses
            .get(&handle.id)
            .and_then(|lens| lens.path_position);
        Ok(camera_path(&snapshot, &handle.id)
            .map(|path| f64::from(staged.or(set).unwrap_or(path.position))))
    });
}

/// `Camera:set_path_position(d)`: where a camera on a Path without a
/// target sits, from this tick.
pub(super) fn add_camera_methods<M: UserDataMethods<CameraHandle>>(methods: &mut M) {
    methods.add_method("set_path_position", |lua, handle, value: f64| {
        let snapshot = current_callback(lua)?;
        if !snapshot.owns(&handle.session) || camera_path(&snapshot, &handle.id).is_none() {
            return Err(mlua::Error::runtime(
                "set_path_position requires a Transform Camera with a Path",
            ));
        }
        let most = f64::from(CameraPath::MAX_POSITION);
        if !(-most..=most).contains(&value) {
            return Err(mlua::Error::runtime(format!(
                "set_path_position takes a number from -{most} to {most}"
            )));
        }
        snapshot.writes_dirty.set(true);
        let mut writes = snapshot.writes.borrow_mut();
        writes
            .cameras
            .lenses
            .entry(handle.id.clone())
            .or_default()
            .path_position = Some(value as f32);
        Ok(())
    });
}

#[cfg(test)]
pub(super) fn handle_for_docs() -> PathHandle {
    PathHandle {
        session: Weak::new(),
        id: String::new(),
        owner: String::new(),
    }
}
