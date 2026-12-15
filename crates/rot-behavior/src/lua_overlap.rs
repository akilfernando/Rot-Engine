//! `host.overlap_all(shape, position[, options])`: every object inside a
//! sphere, box or capsule, in scene order.
use std::rc::Rc;

use mlua::{Lua, Table};

use super::{
    check_physics_query_budget, current_callback, parse_query_options, read_physics_vec3,
    read_query_shape, ObjectHandle,
};

pub(super) fn overlap_all(
    lua: &Lua,
    (shape, position, options): (Table, Table, Option<Table>),
) -> mlua::Result<Table> {
    let snapshot = current_callback(lua)?;
    check_physics_query_budget(&snapshot)?;
    let spec = read_query_shape(&shape, "overlap_all")?;
    let position = read_physics_vec3(&position, "overlap_all position")?;
    let (query, _) = parse_query_options(&snapshot, options.as_ref())?;
    let hits = match snapshot.physics.as_ref() {
        Some(physics) => physics
            .borrow()
            .overlap_all(spec, position, query)
            .map_err(mlua::Error::runtime)?,
        None => Vec::new(),
    };
    let list = lua.create_table_with_capacity(hits.len(), 0)?;
    for hit in hits {
        let id = &snapshot.lookup.scene.objects[hit.owner_index].id;
        let entry = lua.create_table_with_capacity(0, 3)?;
        entry.raw_set(
            "object",
            lua.create_userdata(ObjectHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: id.clone(),
            })?,
        )?;
        entry.raw_set("object_id", id.as_str())?;
        entry.raw_set("is_sensor", hit.is_sensor)?;
        list.raw_push(entry)?;
    }
    Ok(list)
}
