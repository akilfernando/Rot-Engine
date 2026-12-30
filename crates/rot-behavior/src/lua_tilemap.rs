//! `Tilemap:get_cell(x, y)`, `Tilemap:set_cell(x, y, tile)` and
//! `Tilemap:set_cells(x0, y0, x1, y1, tile)` from Lua. Each takes a layer
//! name last; without one it uses the first layer.
//!
//! Changes are staged like other script writes and applied at the end of
//! the tick: every Tilemap a tick changed is rebuilt once, picture and
//! colliders together. Like moved objects, changed cells are not saved by
//! the engine; a script that wants them back keeps them with `host.save`.
use super::*;
use crate::net_share::Limit;

/// The most cells scripts may change in one tick, across all Tilemaps.
pub(super) const MAX_SCRIPT_TILES: usize = 4096;

pub(super) struct TilemapHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl UserData for TilemapHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method(
            "get_cell",
            |lua, handle, (x, y, layer): (i64, i64, Option<LuaString>)| {
                let snapshot = current_callback(lua)?;
                let tilemap = find(&snapshot, handle)?;
                let layer = layer_index(tilemap, "get_cell", layer)?;
                let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
                    return Ok(0);
                };
                // This tick's own changes read back before they are applied.
                let staged = snapshot
                    .writes
                    .borrow()
                    .tiles
                    .get(&handle.id)
                    .and_then(|edits| {
                        edits
                            .iter()
                            .rev()
                            .find(|&&(l, cx, cy, _)| (l, cx, cy) == (layer, x, y))
                            .map(|&(_, _, _, tile)| tile)
                    });
                Ok(staged.unwrap_or_else(|| tilemap.cell(layer, x, y)))
            },
        );
        methods.add_method(
            "set_cell",
            |lua, handle, (x, y, tile, layer): (Value, Value, Value, Option<LuaString>)| {
                let [x, y, tile] = [("x", x), ("y", y), ("tile", tile)]
                    .map(|(name, value)| whole("set_cell", name, value));
                let (x, y) = (x?, y?);
                stage(lua, handle, "set_cell", [x, y, x, y], tile?, layer)
            },
        );
        methods.add_method(
            "set_cells",
            |lua,
             handle,
             (x0, y0, x1, y1, tile, layer): (
                Value,
                Value,
                Value,
                Value,
                Value,
                Option<LuaString>,
            )| {
                let [x0, y0, x1, y1, tile] = [
                    ("x0", x0),
                    ("y0", y0),
                    ("x1", x1),
                    ("y1", y1),
                    ("tile", tile),
                ]
                .map(|(name, value)| whole("set_cells", name, value));
                stage(lua, handle, "set_cells", [x0?, y0?, x1?, y1?], tile?, layer)
            },
        );
    }
}

fn find<'a>(
    snapshot: &'a CallbackSnapshot,
    handle: &TilemapHandle,
) -> mlua::Result<&'a rot_scene::tilemap::Tilemap> {
    snapshot
        .owns(&handle.session)
        .then(|| {
            let owner = *snapshot.lookup.ids.get(&handle.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::Tilemap(tilemap) if component.id == handle.id => Some(tilemap),
                    _ => None,
                })
        })
        .flatten()
        .ok_or_else(|| mlua::Error::runtime("Tilemap is unavailable"))
}

/// The layer a call names, or the first; an unknown name is refused.
fn layer_index(
    tilemap: &rot_scene::tilemap::Tilemap,
    call: &str,
    layer: Option<LuaString>,
) -> mlua::Result<usize> {
    let name = layer.as_ref().map(LuaString::to_str).transpose()?;
    tilemap
        .layer_index(name.as_deref())
        .map_err(|error| mlua::Error::runtime(format!("{call}: {error}")))
}

/// A whole number argument, refused by name otherwise.
fn whole(call: &str, name: &str, value: Value) -> mlua::Result<i64> {
    let number = match value {
        Value::Integer(n) => Some(n),
        Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => Some(n as i64),
        _ => None,
    };
    number.ok_or_else(|| mlua::Error::runtime(format!("{call}: {name} must be a whole number")))
}

/// Check the rectangle and tile against the map and stage the cells.
fn stage(
    lua: &Lua,
    handle: &TilemapHandle,
    call: &str,
    [x0, y0, x1, y1]: [i64; 4],
    tile: i64,
    layer: Option<LuaString>,
) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let tilemap = find(&snapshot, handle)?;
    let layer = layer_index(tilemap, call, layer)?;
    let (width, height) = (i64::from(tilemap.width), i64::from(tilemap.height));
    for (x, y) in [(x0, y0), (x1, y1)] {
        if !(0..width).contains(&x) || !(0..height).contains(&y) {
            return Err(mlua::Error::runtime(format!(
                "{call}: cell {x}, {y} is outside Tilemap {}, which is {width} by {height}",
                handle.id
            )));
        }
    }
    let tiles = i64::from(tilemap.tiles().min(u32::from(u16::MAX)));
    if !(0..=tiles).contains(&tile) {
        return Err(mlua::Error::runtime(format!(
            "{call}: tile {tile} is not on the sheet of Tilemap {}; use 0 to {tiles}",
            handle.id
        )));
    }
    let (left, right) = (x0.min(x1) as u32, x0.max(x1) as u32);
    let (bottom, top) = (y0.min(y1) as u32, y0.max(y1) as u32);
    let count = ((right - left + 1) * (top - bottom + 1)) as usize;
    let mut writes = snapshot.writes.borrow_mut();
    let staged: usize = writes.tiles.values().map(Vec::len).sum();
    if snapshot.shares.used(Limit::Tiles, staged) + count > MAX_SCRIPT_TILES {
        return Err(mlua::Error::runtime(format!(
            "{call}: scripts may change at most {MAX_SCRIPT_TILES} cells in one tick"
        )));
    }
    snapshot.shares.note(Limit::Tiles, count);
    snapshot.writes_dirty.set(true);
    let tile = tile as u16;
    writes
        .tiles
        .entry(handle.id.clone())
        .or_default()
        .extend((bottom..=top).flat_map(|y| (left..=right).map(move |x| (layer, x, y, tile))));
    Ok(())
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
                && matches!(component.kind, Component::Tilemap(_))
        })
        .map(|component| {
            lua.create_userdata(TilemapHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
