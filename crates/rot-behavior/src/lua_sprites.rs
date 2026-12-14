use super::*;
use crate::sprite_animation::{Action, Command, SpriteState, MAX_SPRITE_COMMANDS};

pub(super) struct SpriteHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl SpriteHandle {
    /// The sprite's state at the start of the tick: Play's, or the authored
    /// one for a sprite that is not drawn.
    fn state(&self, snapshot: &CallbackSnapshot) -> mlua::Result<SpriteState> {
        let authored = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            snapshot.lookup.scene.objects[owner]
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::SpriteRenderer(sprite) if component.id == self.id => Some(sprite),
                    _ => None,
                })
        });
        let Some(authored) = authored.flatten() else {
            return Err(mlua::Error::runtime("SpriteRenderer is unavailable"));
        };
        Ok(snapshot
            .sprite_states
            .as_ref()
            .and_then(|states| states.get(&self.id).copied())
            .unwrap_or(SpriteState {
                frame: authored.frame,
                cells: authored.frame_count(),
                playing: false,
            }))
    }

    fn change(&self, lua: &Lua, action: Action) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        let state = self.state(&snapshot)?;
        if let Action::SetFrame(frame) = action {
            if frame >= state.cells {
                return Err(mlua::Error::runtime(format!(
                    "SpriteRenderer frame must be between 0 and {}",
                    state.cells - 1
                )));
            }
        }
        let mut writes = snapshot.writes.borrow_mut();
        if writes.sprites.len() >= MAX_SPRITE_COMMANDS {
            return Err(mlua::Error::runtime(
                "too many SpriteRenderer commands in this tick",
            ));
        }
        writes.sprites.push(Command {
            id: self.id.clone(),
            action,
        });
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for SpriteHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("frame", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.state(&snapshot)?.frame)
        });
        fields.add_field_method_get("is_playing", |lua, handle| {
            let snapshot = current_callback(lua)?;
            Ok(handle.state(&snapshot)?.playing)
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("set_frame", |lua, handle, frame: u32| {
            handle.change(lua, Action::SetFrame(frame))
        });
        methods.add_method("play", |lua, handle, ()| handle.change(lua, Action::Play));
        methods.add_method("stop", |lua, handle, ()| handle.change(lua, Action::Stop));
        methods.add_method("set_flip", |lua, handle, (x, y): (bool, bool)| {
            handle.change(lua, Action::Flip(x, y))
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
                && matches!(component.kind, Component::SpriteRenderer(_))
        })
        .map(|component| {
            lua.create_userdata(SpriteHandle {
                session: Rc::downgrade(&snapshot.lookup.session),
                id: component.id.clone(),
                owner: object.id.clone(),
            })
        })
        .transpose()
}
