use super::*;
use rot_scene::component_audio::{AudioCommand, AudioSource, SourceAction};

pub(super) struct AudioSourceHandle {
    pub(super) session: Weak<ObjectSession>,
    pub(super) id: String,
    pub(super) owner: String,
}

impl AudioSourceHandle {
    fn source<'a>(&self, snapshot: &'a CallbackSnapshot) -> mlua::Result<&'a AudioSource> {
        let source = snapshot
            .owns(&self.session)
            .then(|| {
                let index = *snapshot.lookup.ids.get(&self.owner)?;
                snapshot.lookup.scene.objects[index]
                    .components
                    .iter()
                    .find_map(|component| match &component.kind {
                        Component::AudioSource(source) if component.id == self.id => Some(source),
                        _ => None,
                    })
            })
            .flatten();
        source.ok_or_else(|| mlua::Error::runtime("AudioSource is unavailable"))
    }

    fn change(&self, lua: &Lua, action: SourceAction) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.source(&snapshot)?;
        let mut writes = snapshot.writes.borrow_mut();
        if writes.audio.len() >= crate::MAX_AUDIO_REQUESTS_PER_STEP {
            return Err(mlua::Error::runtime(
                "too many AudioSource commands in this tick",
            ));
        }
        writes.audio.push(AudioCommand {
            source_id: self.id.clone(),
            action,
        });
        snapshot.writes_dirty.set(true);
        Ok(())
    }
}

impl UserData for AudioSourceHandle {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("is_playing", |lua, handle| {
            let snapshot = current_callback(lua)?;
            handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .is_some_and(|state| state.is_playing()))
        });
        fields.add_field_method_get("volume", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let source = handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .map_or(source.volume, |state| state.volume))
        });
        fields.add_field_method_get("pitch", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let source = handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .map_or(source.pitch, |state| state.pitch))
        });
        fields.add_field_method_get("looping", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let source = handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .map_or(source.looping, |state| state.looping))
        });
    }

    fn add_methods<M: UserDataMethods<Self>>(methods: &mut M) {
        methods.add_method("play", |lua, handle, ()| {
            handle.change(lua, SourceAction::Play)
        });
        methods.add_method("stop", |lua, handle, ()| {
            handle.change(lua, SourceAction::Stop)
        });
        methods.add_method("pause", |lua, handle, ()| {
            handle.change(lua, SourceAction::Pause)
        });
        methods.add_method("set_volume", |lua, handle, value: f32| {
            handle.change(
                lua,
                SourceAction::SetVolume(value_in(value, 0.0, 1.0, "volume")?),
            )
        });
        methods.add_method("set_pitch", |lua, handle, value: f32| {
            handle.change(
                lua,
                SourceAction::SetPitch(value_in(value, 0.1, 3.0, "pitch")?),
            )
        });
        methods.add_method("set_looping", |lua, handle, value: bool| {
            handle.change(lua, SourceAction::SetLooping(value))
        });
        methods.add_method("play_one_shot", |lua, handle, value: Option<f32>| {
            handle.change(
                lua,
                SourceAction::OneShot(value_in(value.unwrap_or(1.0), 0.0, 1.0, "volume")?),
            )
        });
    }
}

fn value_in(value: f32, min: f32, max: f32, label: &str) -> mlua::Result<f32> {
    if (min..=max).contains(&value) {
        Ok(value)
    } else {
        Err(mlua::Error::runtime(format!(
            "AudioSource {label} must be between {min} and {max}"
        )))
    }
}
