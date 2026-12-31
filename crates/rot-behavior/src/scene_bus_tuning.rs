//! A bus's effects as scripts change them: every staged change in the order
//! made, and the `host.audio` calls for the equaliser, compressor and reverb
//! and echo tuning. A change is staged for the end of the tick, as the other
//! bus calls are; readers give the value reached by then.
use super::SceneCallback;
use rot_scene::audio_mixer::{
    AudioMixerState, BusCompressor, BusEffects, BusEq, EffectFade, MASTER_BUS,
};

/// One staged change to a bus's effects.
#[derive(Clone, Copy, Debug)]
pub(super) enum BusEdit {
    /// Move every effect to a snapshot's over some seconds, counted in ticks
    /// of the last.
    Snapshot(BusEffects, f32, f32),
    LowPass(Option<f32>),
    HighPass(Option<f32>),
    Reverb(f32),
    Echo(f32),
    ReverbSize(f32),
    ReverbDamping(f32),
    EchoMs(f32),
    EchoFeedback(f32),
    Eq(Option<BusEq>),
    Compressor(Option<BusCompressor>),
}

impl BusEdit {
    fn apply(self, effects: &mut BusEffects) {
        match self {
            Self::Snapshot(snapshot, ..) => *effects = snapshot,
            Self::LowPass(cutoff) => effects.low_pass_hz = cutoff,
            Self::HighPass(cutoff) => effects.high_pass_hz = cutoff,
            Self::Reverb(value) => effects.reverb = value,
            Self::Echo(value) => effects.echo = value,
            Self::ReverbSize(value) => effects.reverb_size = value,
            Self::ReverbDamping(value) => effects.reverb_damping = value,
            Self::EchoMs(value) => effects.echo_ms = value,
            Self::EchoFeedback(value) => effects.echo_feedback_db = value,
            Self::Eq(eq) => effects.eq = eq,
            Self::Compressor(compressor) => effects.compressor = compressor,
        }
    }
}

/// The effects a bus holds and its move to them, if it is on the way.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Moving {
    target: BusEffects,
    fade: Option<EffectFade>,
}

impl Moving {
    fn of(mixer: &AudioMixerState, id: &str) -> Option<Self> {
        let bus = mixer.settings.buses.iter().find(|bus| bus.id == id)?;
        Some(Self {
            target: bus.effects(),
            fade: mixer.effect_fades.get(id).copied(),
        })
    }

    fn reached(&self) -> BusEffects {
        self.fade
            .map_or(self.target, |fade| fade.reached(&self.target))
    }

    fn edit(&mut self, edit: BusEdit) {
        if let BusEdit::Snapshot(snapshot, seconds, step) = edit {
            let wet = self.fade.map_or(self.target.filters_wet(), |fade| {
                fade.filters(&self.target).map(|filter| filter.wet)
            });
            self.fade = EffectFade::new(self.reached(), wet, &snapshot, seconds)
                .map(|fade| EffectFade { step, ..fade });
            self.target = snapshot;
            return;
        }
        edit.apply(&mut self.target);
        // Set where the move began as well as where it ends, the one effect
        // stands still while the others go on.
        if let Some(fade) = &mut self.fade {
            edit.apply(&mut fade.from);
            let filters = self.target.filters_wet();
            match edit {
                BusEdit::LowPass(_) => fade.wet[0] = filters[0],
                BusEdit::HighPass(_) => fade.wet[1] = filters[1],
                _ => {}
            }
        }
        self.fade = self.fade.filter(|fade| fade.moves(&self.target));
    }
}

/// What `edits` leave each bus at, for the buses they change.
pub(super) fn changed(
    mixer: &AudioMixerState,
    edits: &[(String, BusEdit)],
) -> Vec<(String, Moving)> {
    let mut buses: Vec<(String, Moving)> = Vec::new();
    for (id, edit) in edits {
        let at = buses.iter().position(|(bus, _)| bus == id).or_else(|| {
            buses.push((id.clone(), Moving::of(mixer, id)?));
            Some(buses.len() - 1)
        });
        if let Some(at) = at {
            buses[at].1.edit(*edit);
        }
    }
    buses.retain(|(id, moving)| Moving::of(mixer, id).as_ref() != Some(moving));
    buses
}

pub(super) fn commit(mixer: &mut AudioMixerState, changed: Vec<(String, Moving)>) {
    for (id, moving) in changed {
        if let Some(bus) = mixer.settings.buses.iter_mut().find(|bus| bus.id == id) {
            bus.set_effects(moving.target);
        }
        match moving.fade {
            Some(fade) => mixer.effect_fades.insert(id, fade),
            None => mixer.effect_fades.remove(&id),
        };
    }
}

/// One of a reverb's or echo's settings.
#[derive(Clone, Copy)]
pub(crate) enum Tuning {
    ReverbSize,
    ReverbDamping,
    EchoTime,
    EchoFeedback,
}

/// The fields a script may give `set_bus_eq`, and `set_bus_compressor`.
pub(super) const EQ_FIELDS: [&str; 7] = [
    "low_hz",
    "low_db",
    "mid_hz",
    "mid_db",
    "mid_octaves",
    "high_hz",
    "high_db",
];
pub(super) const COMPRESSOR_FIELDS: [&str; 5] = [
    "threshold_db",
    "ratio",
    "attack_ms",
    "release_ms",
    "makeup_db",
];

fn eq_field<'a>(eq: &'a mut BusEq, name: &str) -> Option<&'a mut f32> {
    Some(match name {
        "low_hz" => &mut eq.low_hz,
        "low_db" => &mut eq.low_db,
        "mid_hz" => &mut eq.mid_hz,
        "mid_db" => &mut eq.mid_db,
        "mid_octaves" => &mut eq.mid_octaves,
        "high_hz" => &mut eq.high_hz,
        "high_db" => &mut eq.high_db,
        _ => return None,
    })
}

fn compressor_field<'a>(compressor: &'a mut BusCompressor, name: &str) -> Option<&'a mut f32> {
    Some(match name {
        "threshold_db" => &mut compressor.threshold_db,
        "ratio" => &mut compressor.ratio,
        "attack_ms" => &mut compressor.attack_ms,
        "release_ms" => &mut compressor.release_ms,
        "makeup_db" => &mut compressor.makeup_db,
        _ => return None,
    })
}

/// An equaliser's fields as name and value, in file order.
pub(crate) fn eq_values(eq: &BusEq) -> [(&'static str, f32); 7] {
    let mut eq = *eq;
    EQ_FIELDS.map(|name| (name, *eq_field(&mut eq, name).expect("known field")))
}

pub(crate) fn compressor_values(compressor: &BusCompressor) -> [(&'static str, f32); 5] {
    let mut compressor = *compressor;
    COMPRESSOR_FIELDS.map(|name| {
        (
            name,
            *compressor_field(&mut compressor, name).expect("known field"),
        )
    })
}

fn refused(problem: String) -> mlua::Error {
    mlua::Error::runtime(format!("Audio bus {problem}"))
}

impl SceneCallback {
    pub(super) fn stage_effect(&self, id: String, edit: BusEdit) {
        self.writes.borrow_mut().bus_edits.push((id, edit));
    }

    /// The effects reached by a bus, as a script reads them.
    pub(super) fn bus_effects(&self, name: &str) -> mlua::Result<BusEffects> {
        Ok(self.mixer.effects(&self.bus(name)?.id))
    }

    /// The bus's effects as they will be after this tick's changes so far,
    /// so two partial changes in one tick add up.
    fn staged(&self, id: &str) -> BusEffects {
        let Some(mut moving) = Moving::of(&self.mixer, id) else {
            return BusEffects::default();
        };
        for (staged, edit) in &self.writes.borrow().bus_edits {
            if staged == id {
                moving.edit(*edit);
            }
        }
        moving.reached()
    }

    pub(crate) fn bus_tuning(&self, name: &str, tuning: Tuning) -> mlua::Result<f32> {
        let effects = self.bus_effects(name)?;
        Ok(match tuning {
            Tuning::ReverbSize => effects.reverb_size,
            Tuning::ReverbDamping => effects.reverb_damping,
            Tuning::EchoTime => effects.echo_ms,
            Tuning::EchoFeedback => effects.echo_feedback_db,
        })
    }

    pub(crate) fn set_bus_tuning(
        &self,
        name: &str,
        tuning: Tuning,
        value: f64,
    ) -> mlua::Result<()> {
        let bus = self.bus(name)?;
        let mut candidate = BusEffects::default();
        let value = value as f32;
        let edit = match tuning {
            Tuning::ReverbSize => BusEdit::ReverbSize(value),
            Tuning::ReverbDamping => BusEdit::ReverbDamping(value),
            Tuning::EchoTime => BusEdit::EchoMs(value),
            Tuning::EchoFeedback => BusEdit::EchoFeedback(value),
        };
        edit.apply(&mut candidate);
        candidate.validate().map_err(refused)?;
        if bus.id == MASTER_BUS {
            return Err(mlua::Error::runtime(match tuning {
                Tuning::ReverbSize | Tuning::ReverbDamping => {
                    "Master cannot have reverb; add it to the other buses"
                }
                Tuning::EchoTime | Tuning::EchoFeedback => {
                    "Master cannot have an echo; add it to the other buses"
                }
            }));
        }
        let id = bus.id.clone();
        self.stage_effect(id, edit);
        Ok(())
    }

    pub(crate) fn bus_eq(&self, name: &str) -> mlua::Result<Option<BusEq>> {
        Ok(self.bus_effects(name)?.eq)
    }

    pub(crate) fn bus_compressor(&self, name: &str) -> mlua::Result<Option<BusCompressor>> {
        Ok(self.bus_effects(name)?.compressor)
    }

    /// Set some of a bus's equaliser fields, keeping the rest (or the
    /// defaults, for a bus without one); `None` removes it.
    pub(crate) fn set_bus_eq(
        &self,
        name: &str,
        fields: Option<Vec<(String, f64)>>,
    ) -> mlua::Result<()> {
        let id = self.bus(name)?.id.clone();
        let eq = match fields {
            None => None,
            Some(fields) => {
                let mut eq = self.staged(&id).eq.unwrap_or_default();
                for (field, value) in fields {
                    *eq_field(&mut eq, &field).ok_or_else(|| {
                        mlua::Error::runtime(format!("Unknown EQ field {field:?}"))
                    })? = value as f32;
                }
                eq.validate().map_err(refused)?;
                Some(eq)
            }
        };
        self.stage_effect(id, BusEdit::Eq(eq));
        Ok(())
    }

    /// The same for the compressor.
    pub(crate) fn set_bus_compressor(
        &self,
        name: &str,
        fields: Option<Vec<(String, f64)>>,
    ) -> mlua::Result<()> {
        let id = self.bus(name)?.id.clone();
        let compressor = match fields {
            None => None,
            Some(fields) => {
                let mut compressor = self.staged(&id).compressor.unwrap_or_default();
                for (field, value) in fields {
                    *compressor_field(&mut compressor, &field).ok_or_else(|| {
                        mlua::Error::runtime(format!("Unknown compressor field {field:?}"))
                    })? = value as f32;
                }
                compressor.validate().map_err(refused)?;
                Some(compressor)
            }
        };
        self.stage_effect(id, BusEdit::Compressor(compressor));
        Ok(())
    }
}
