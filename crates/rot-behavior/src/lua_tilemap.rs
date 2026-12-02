//! `Tilemap:get_cell(x, y)`: read one cell of a Tilemap from Lua.
use super::*;

pub(super) struct TilemapHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl UserData for TilemapHandle {
    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("get_cell", |lua, handle, (x, y): (i64, i64)| {
            let snapshot = current_callback(lua)?;
            let tilemap = snapshot
                .owns(&handle.session)
                .then(|| {
                    let owner = *snapshot.lookup.ids.get(&handle.owner)?;
                    snapshot.lookup.scene.objects[owner]
                        .components
                        .iter()
                        .find_map(|component| match &component.kind {
                            Component::Tilemap(tilemap) if component.id == handle.id => {
                                Some(tilemap)
                            }
                            _ => None,
                        })
                })
                .flatten()
                .ok_or_else(|| mlua::Error::runtime("Tilemap is unavailable"))?;
            Ok(match (u32::try_from(x), u32::try_from(y)) {
                (Ok(x), Ok(y)) => tilemap.cell(x, y),
                _ => 0,
            })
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
