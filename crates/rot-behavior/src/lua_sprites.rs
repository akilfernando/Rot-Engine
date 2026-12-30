use super::*;
use crate::net_share::Limit;
use crate::sprite_animation::{Action, Command, SpriteState, MAX_SPRITE_COMMANDS};
use rot_scene::sprite::SpriteRenderer;

pub(super) struct SpriteHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl SpriteHandle {
    /// The authored sprite and its object's name, while this script's
    /// session draws it.
    fn authored<'a>(
        &self,
        snapshot: &'a CallbackSnapshot,
    ) -> mlua::Result<(&'a SpriteRenderer, &'a str)> {
        let found = snapshot.owns(&self.session).then(|| {
            let owner = *snapshot.lookup.ids.get(&self.owner)?;
            let object = &snapshot.lookup.scene.objects[owner];
            object
                .components
                .iter()
                .find_map(|component| match &component.kind {
                    Component::SpriteRenderer(sprite) if component.id == self.id => Some(sprite),
                    _ => None,
                })
                .map(|sprite| (sprite, object.name.as_str()))
        });
        found.flatten().ok_or_else(|| {
            component_edits::unavailable(snapshot, self, "SpriteRenderer is unavailable")
        })
    }

    /// The sprite's state at the start of the tick: Play's, or the authored
    /// one for a sprite that is not drawn.
    fn state(&self, snapshot: &CallbackSnapshot) -> mlua::Result<SpriteState> {
        let (authored, _) = self.authored(snapshot)?;
        Ok(snapshot
            .sprite_states
            .as_ref()
            .and_then(|states| states.get(&self.id).copied())
            .unwrap_or(SpriteState {
                frame: authored.frame,
                frame_count: authored.frame_count(),
                playing: false,
                clip: authored.default_clip_index(),
            }))
    }

    /// `play()` plays the current clip; `play(name)` switches to a named one.
    fn play(&self, lua: &Lua, name: Option<LuaString>) -> mlua::Result<()> {
        let Some(name) = name else {
            return self.change(lua, Action::Play);
        };
        let clip = {
            let snapshot = current_callback(lua)?;
            let (authored, object) = self.authored(&snapshot)?;
            let name = name.to_str()?;
            authored.clip_index(&name).ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "SpriteRenderer on {object} has no clip named \"{name}\""
                ))
            })?
        };
        self.change(lua, Action::PlayClip(clip))
    }

    fn change(&self, lua: &Lua, action: Action) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        let state = self.state(&snapshot)?;
        if let Action::SetFrame(frame) = action {
            if frame >= state.frame_count {
                return Err(mlua::Error::runtime(format!(
                    "SpriteRenderer frame must be between 0 and {}",
                    state.frame_count - 1
                )));
            }
        }
        let mut writes = snapshot.writes.borrow_mut();
        if snapshot.shares.used(Limit::Sprites, writes.sprites.len()) >= MAX_SPRITE_COMMANDS {
            return Err(mlua::Error::runtime(
                "too many SpriteRenderer commands in this tick",
            ));
        }
        snapshot.shares.note(Limit::Sprites, 1);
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
        fields.add_field_method_get("clip", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let clip = handle.state(&snapshot)?.clip;
            let (authored, _) = handle.authored(&snapshot)?;
            clip.and_then(|index| authored.clips.get(index))
                .map(|clip| lua.create_string(&clip.name))
                .transpose()
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        component_edits::add_remove(methods);
        methods.add_method("set_frame", |lua, handle, frame: u32| {
            handle.change(lua, Action::SetFrame(frame))
        });
        methods.add_method("play", |lua, handle, name: Option<LuaString>| {
            handle.play(lua, name)
        });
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
