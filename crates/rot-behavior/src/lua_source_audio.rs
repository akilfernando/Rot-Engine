use super::beat::SoundOptions;
use super::*;
use crate::net_share::Limit;
use rot_scene::component_audio::{
    AudioCommand, AudioSource, BeatRequest, SourceAction, MAX_DOPPLER, MAX_FADE_SECONDS,
};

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
        source.ok_or_else(|| {
            component_edits::unavailable(snapshot, self, "AudioSource is unavailable")
        })
    }

    fn change(&self, lua: &Lua, action: SourceAction) -> mlua::Result<()> {
        let snapshot = current_callback(lua)?;
        self.source(&snapshot)?;
        let mut writes = snapshot.writes.borrow_mut();
        if snapshot.shares.used(Limit::Sounds, writes.audio.len())
            >= crate::MAX_AUDIO_REQUESTS_PER_STEP
        {
            return Err(mlua::Error::runtime(
                "too many AudioSource commands in this tick",
            ));
        }
        snapshot.shares.note(Limit::Sounds, 1);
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
                .map_or(source.volume, |state| state.level()))
        });
        fields.add_field_method_get("pitch", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let source = handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .map_or(source.pitch, |state| state.pitch))
        });
        fields.add_field_method_get("doppler", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let source = handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .map_or(source.doppler, |state| state.doppler))
        });
        fields.add_field_method_get("occlusion", |lua, handle| {
            let snapshot = current_callback(lua)?;
            let source = handle.source(&snapshot)?;
            Ok(snapshot
                .audio_sources
                .get(&handle.id)
                .map_or(source.occlusion, |state| state.occlusion))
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
        component_edits::add_remove(methods);
        methods.add_method("play", |lua, handle, options: Option<Table>| {
            let options = SoundOptions::read(options, false)?;
            handle.change(
                lua,
                options.on.map_or(SourceAction::Play, |on| {
                    SourceAction::OnBeat(on, BeatRequest::Play)
                }),
            )
        });
        methods.add_method("stop", |lua, handle, options: Option<Table>| {
            let options = SoundOptions::read(options, false)?;
            handle.change(
                lua,
                options.on.map_or(SourceAction::Stop, |on| {
                    SourceAction::OnBeat(on, BeatRequest::Stop)
                }),
            )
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
        methods.add_method("set_doppler", |lua, handle, value: f32| {
            handle.change(
                lua,
                SourceAction::SetDoppler(value_in(value, 0.0, MAX_DOPPLER, "doppler")?),
            )
        });
        methods.add_method("set_occlusion", |lua, handle, value: f32| {
            handle.change(
                lua,
                SourceAction::SetOcclusion(value_in(value, 0.0, 1.0, "occlusion")?),
            )
        });
        methods.add_method("set_looping", |lua, handle, value: bool| {
            handle.change(lua, SourceAction::SetLooping(value))
        });
        methods.add_method("fade_in", |lua, handle, seconds: f32| {
            handle.change(
                lua,
                SourceAction::FadeIn {
                    seconds: fade_seconds(seconds)?,
                    equal_power: false,
                },
            )
        });
        methods.add_method("fade_out", |lua, handle, seconds: f32| {
            handle.change(
                lua,
                SourceAction::FadeOut {
                    seconds: fade_seconds(seconds)?,
                    equal_power: false,
                },
            )
        });
        methods.add_method("fade_to", |lua, handle, (volume, seconds): (f32, f32)| {
            handle.change(
                lua,
                SourceAction::FadeTo {
                    volume: value_in(volume, 0.0, 1.0, "volume")?,
                    seconds: fade_seconds(seconds)?,
                },
            )
        });
        // `play_one_shot(volume, options)`, either left out.
        methods.add_method(
            "play_one_shot",
            |lua, handle, (volume, options): (Value, Option<Table>)| {
                let (volume, options) = match volume {
                    Value::Table(options) => (None, SoundOptions::read(Some(options), true)?),
                    volume => (
                        lua.unpack::<Option<f32>>(volume)?,
                        SoundOptions::read(options, true)?,
                    ),
                };
                let volume = volume.or(options.volume).unwrap_or(1.0);
                let volume = value_in(volume, 0.0, 1.0, "volume")?;
                handle.change(
                    lua,
                    options.on.map_or(SourceAction::OneShot(volume), |on| {
                        SourceAction::OnBeat(on, BeatRequest::OneShot(volume))
                    }),
                )
            },
        );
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

/// Fade lengths scripts may ask for: 0 (at once) up to ten minutes.
pub(super) fn fade_seconds(seconds: f32) -> mlua::Result<f32> {
    if (0.0..=MAX_FADE_SECONDS).contains(&seconds) {
        Ok(seconds)
    } else {
        Err(mlua::Error::runtime(format!(
            "fade seconds must be between 0 and {MAX_FADE_SECONDS}"
        )))
    }
}

/// `host.audio.crossfade(from, to, seconds, options)`: `from` fades out and
/// stops, `to` fades in from where it is (from silence if stopped), both on
/// sine and cosine curves so the summed power stays level. On a beat or
/// bar, `to` starts there from its first beat.
pub(super) fn crossfade(
    lua: &Lua,
    from: &AudioSourceHandle,
    to: &AudioSourceHandle,
    seconds: f32,
    options: &SoundOptions,
) -> mlua::Result<()> {
    let seconds = fade_seconds(seconds)?;
    if from.id == to.id {
        return Err(mlua::Error::runtime(
            "crossfade needs two different AudioSources",
        ));
    }
    {
        let snapshot = current_callback(lua)?;
        from.source(&snapshot)?;
        to.source(&snapshot)?;
        let staged = snapshot.writes.borrow().audio.len();
        if snapshot.shares.used(Limit::Sounds, staged) + 2 > crate::MAX_AUDIO_REQUESTS_PER_STEP {
            return Err(mlua::Error::runtime(
                "too many AudioSource commands in this tick",
            ));
        }
    }
    if let Some(on) = options.on {
        from.change(lua, SourceAction::OnBeat(on, BeatRequest::FadeOut(seconds)))?;
        return to.change(lua, SourceAction::OnBeat(on, BeatRequest::FadeIn(seconds)));
    }
    from.change(
        lua,
        SourceAction::FadeOut {
            seconds,
            equal_power: true,
        },
    )?;
    to.change(
        lua,
        SourceAction::FadeIn {
            seconds,
            equal_power: true,
        },
    )
}

/// `host.audio.fade_bus`, `host.audio.crossfade` and the mixer snapshots.
pub(super) fn add_audio_fades(lua: &Lua, audio: &mlua::Table) -> mlua::Result<()> {
    audio.raw_set(
        "fade_bus",
        lua.create_function(|lua, (name, volume, seconds): (LuaString, f64, f64)| {
            current_callback(lua)?
                .scene
                .fade_bus(name.to_str()?.as_ref(), volume, seconds)
        })?,
    )?;
    audio.raw_set(
        "set_snapshot",
        lua.create_function(|lua, (name, seconds): (LuaString, f64)| {
            current_callback(lua)?
                .scene
                .set_snapshot(name.to_str()?.as_ref(), seconds)
        })?,
    )?;
    audio.raw_set(
        "snapshots",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.snapshots()))?,
    )?;
    audio.raw_set(
        "snapshot",
        lua.create_function(|lua, ()| Ok(current_callback(lua)?.scene.snapshot()))?,
    )?;
    audio.raw_set(
        "crossfade",
        lua.create_function(
            |lua,
             (from, to, seconds, options): (
                mlua::AnyUserData,
                mlua::AnyUserData,
                f32,
                Option<Table>,
            )| {
                let from = from.borrow::<AudioSourceHandle>()?;
                let to = to.borrow::<AudioSourceHandle>()?;
                crossfade(
                    lua,
                    &from,
                    &to,
                    seconds,
                    &SoundOptions::read(options, false)?,
                )
            },
        )?,
    )
}
