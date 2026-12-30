//! The beat clock for scripts: `host.audio.beat` and its neighbours, the
//! `{on = "beat"}` option sounds take, and the `on_beat` callback.
use super::*;
use crate::net_share::Limit;
use mlua::Integer;
use rot_scene::{
    audio_beat::{BeatUnit, BEATS_IN_BAR_RANGE, TEMPO_RANGE},
    component_audio::{AudioCommand, ClockRequest, SourceAction},
};

/// What a script passes to a sound: when it is for, and a one shot's volume.
#[derive(Default)]
pub(super) struct SoundOptions {
    pub(super) on: Option<BeatUnit>,
    pub(super) volume: Option<f32>,
}

impl SoundOptions {
    /// Read an options table. `volume` is allowed only where `one_shot`.
    pub(super) fn read(options: Option<Table>, one_shot: bool) -> mlua::Result<Self> {
        let mut read = Self::default();
        let Some(options) = options else {
            return Ok(read);
        };
        for pair in options.pairs::<Value, Value>() {
            let (key, value) = pair?;
            let name = match &key {
                Value::String(name) => name.to_string_lossy(),
                _ => String::new(),
            };
            match (name.as_str(), value) {
                ("on", Value::String(on)) if on == "beat" => read.on = Some(BeatUnit::Beat),
                ("on", Value::String(on)) if on == "bar" => read.on = Some(BeatUnit::Bar),
                ("on", _) => return Err(mlua::Error::runtime("on takes \"beat\" or \"bar\"")),
                ("volume", Value::Number(volume)) if one_shot => read.volume = Some(volume as f32),
                ("volume", Value::Integer(volume)) if one_shot => read.volume = Some(volume as f32),
                (_, _) => {
                    return Err(mlua::Error::runtime(if one_shot {
                        "play_one_shot options are on and volume"
                    } else {
                        "the only option here is on"
                    }))
                }
            }
        }
        Ok(read)
    }
}

/// Stage a change to the scene's clock with the tick's sound commands, so
/// it keeps its place among them.
fn change(lua: &Lua, request: ClockRequest) -> mlua::Result<()> {
    let snapshot = current_callback(lua)?;
    let mut writes = snapshot.writes.borrow_mut();
    if snapshot.shares.used(Limit::Sounds, writes.audio.len()) >= crate::MAX_AUDIO_REQUESTS_PER_STEP
    {
        return Err(mlua::Error::runtime(
            "too many AudioSource commands in this tick",
        ));
    }
    snapshot.shares.note(Limit::Sounds, 1);
    writes.audio.push(AudioCommand {
        source_id: String::new(),
        action: SourceAction::Clock(request),
    });
    snapshot.writes_dirty.set(true);
    Ok(())
}

fn tempo_in(tempo: f64) -> mlua::Result<f64> {
    if TEMPO_RANGE.contains(&tempo) {
        return Ok(tempo);
    }
    Err(mlua::Error::runtime(format!(
        "tempo must be between {} and {} beats a minute",
        TEMPO_RANGE.start(),
        TEMPO_RANGE.end()
    )))
}

pub(super) fn install(lua: &Lua, audio: &Table) -> mlua::Result<()> {
    audio.raw_set(
        "beat",
        lua.create_function(|lua, ()| {
            Ok(match current_callback(lua)?.beat_clock.map(|c| c.place()) {
                Some((bar, beat, part)) => (Some(bar), Some(beat), Some(part)),
                None => (None, None, None),
            })
        })?,
    )?;
    audio.raw_set(
        "tempo",
        lua.create_function(|lua, ()| {
            Ok(current_callback(lua)?
                .beat_clock
                .map(|clock| clock.count.tempo))
        })?,
    )?;
    audio.raw_set(
        "start_clock",
        lua.create_function(|lua, (tempo, beats): (f64, Option<Integer>)| {
            let beats_in_bar = u32::try_from(beats.unwrap_or(4))
                .ok()
                .filter(|beats| BEATS_IN_BAR_RANGE.contains(beats))
                .ok_or_else(|| {
                    mlua::Error::runtime(format!(
                        "beats in a bar must be between {} and {}",
                        BEATS_IN_BAR_RANGE.start(),
                        BEATS_IN_BAR_RANGE.end()
                    ))
                })?;
            change(
                lua,
                ClockRequest::Start {
                    tempo: tempo_in(tempo)?,
                    beats_in_bar,
                },
            )
        })?,
    )?;
    audio.raw_set(
        "stop_clock",
        lua.create_function(|lua, ()| change(lua, ClockRequest::Stop))?,
    )?;
    audio.raw_set(
        "set_tempo",
        lua.create_function(|lua, tempo: f64| change(lua, ClockRequest::Tempo(tempo_in(tempo)?)))?,
    )
}

impl Module {
    pub(crate) fn handles_beat(&self) -> bool {
        self.on_beat.is_some()
    }

    /// `on_beat(transform, properties, bar, beat, host)`, both from 1.
    pub(crate) fn invoke_beat(
        &mut self,
        engine: &Engine,
        transform: &Transform,
        (bar, beat): (i64, i64),
        attempt: u64,
    ) -> Result<Transform, Diagnostic> {
        let callback = self.on_beat.as_ref().expect("checked beat callback");
        self.last_attempt = attempt;
        engine.debug_phase(Phase::Update);
        let invoke = || -> mlua::Result<Table> {
            let pose = transform_table(&engine.lua, transform)?;
            engine.profile_callback(Profile::Beat, callback, Some(&self.source_hash), || {
                callback.call::<()>((&pose, &self.props, bar, beat, &self.host))
            })?;
            Ok(pose)
        };
        let output =
            invoke().map_err(|e| engine.error(e, Phase::Update, DiagnosticCode::Runtime))?;
        if let Some(code) = engine.failure.get() {
            return Err(Diagnostic::plain(
                code,
                Phase::Update,
                "behavior instruction budget or cancellation triggered",
            ));
        }
        read_transform(&output)
            .map_err(|e| engine.error(e, Phase::Output, DiagnosticCode::InvalidOutput))
    }
}

#[cfg(test)]
#[path = "lua_beat_tests.rs"]
mod tests;
