//! `host.audio` calls for a bus's equaliser, compressor and reverb and echo
//! tuning. A call stages its change for the end of the tick, as the other
//! bus calls do; readers give the committed value.
use super::{SceneCallback, SceneWrites};
use rot_scene::audio_mixer::{AudioBus, BusCompressor, BusEq, MASTER_BUS};

/// One staged change to a bus's effects.
#[derive(Clone, Copy, Debug)]
pub(super) enum BusEdit {
    ReverbSize(f32),
    ReverbDamping(f32),
    EchoMs(f32),
    EchoFeedback(f32),
    Eq(Option<BusEq>),
    Compressor(Option<BusCompressor>),
}

impl BusEdit {
    pub(super) fn apply(self, bus: &mut AudioBus) {
        match self {
            Self::ReverbSize(value) => bus.reverb_size = value,
            Self::ReverbDamping(value) => bus.reverb_damping = value,
            Self::EchoMs(value) => bus.echo_ms = value,
            Self::EchoFeedback(value) => bus.echo_feedback_db = value,
            Self::Eq(eq) => bus.eq = eq,
            Self::Compressor(compressor) => bus.compressor = compressor,
        }
    }
}

/// Whether committing `writes` would change any bus's effects.
pub(super) fn changes(buses: &[AudioBus], writes: &SceneWrites) -> bool {
    writes.bus_edits.iter().any(|(id, edit)| {
        buses.iter().find(|bus| &bus.id == id).is_some_and(|bus| {
            let mut changed = bus.clone();
            edit.apply(&mut changed);
            changed != *bus
        })
    })
}

/// Apply `writes`' bus effect changes in the order they were made.
pub(super) fn commit(buses: &mut [AudioBus], writes: &SceneWrites) {
    for (id, edit) in &writes.bus_edits {
        if let Some(bus) = buses.iter_mut().find(|bus| &bus.id == id) {
            edit.apply(bus);
        }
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
    /// The bus's equaliser or compressor as it will be after this tick's
    /// changes so far, so two partial changes in one tick add up.
    fn staged(&self, id: &str) -> (Option<BusEq>, Option<BusCompressor>) {
        let bus = self.mixer.settings.buses.iter().find(|bus| bus.id == id);
        let mut eq = bus.and_then(|bus| bus.eq);
        let mut compressor = bus.and_then(|bus| bus.compressor);
        for (staged, edit) in &self.writes.borrow().bus_edits {
            match edit {
                BusEdit::Eq(value) if staged == id => eq = *value,
                BusEdit::Compressor(value) if staged == id => compressor = *value,
                _ => {}
            }
        }
        (eq, compressor)
    }

    pub(crate) fn bus_tuning(&self, name: &str, tuning: Tuning) -> mlua::Result<f32> {
        let bus = self.bus(name)?;
        Ok(match tuning {
            Tuning::ReverbSize => bus.reverb_size,
            Tuning::ReverbDamping => bus.reverb_damping,
            Tuning::EchoTime => bus.echo_ms,
            Tuning::EchoFeedback => bus.echo_feedback_db,
        })
    }

    pub(crate) fn set_bus_tuning(
        &self,
        name: &str,
        tuning: Tuning,
        value: f64,
    ) -> mlua::Result<()> {
        let bus = self.bus(name)?;
        let mut candidate = AudioBus::new(bus.id.clone(), bus.name.clone());
        let value = value as f32;
        let edit = match tuning {
            Tuning::ReverbSize => BusEdit::ReverbSize(value),
            Tuning::ReverbDamping => BusEdit::ReverbDamping(value),
            Tuning::EchoTime => BusEdit::EchoMs(value),
            Tuning::EchoFeedback => BusEdit::EchoFeedback(value),
        };
        edit.apply(&mut candidate);
        candidate.validate_tuning().map_err(refused)?;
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
        self.writes.borrow_mut().bus_edits.push((id, edit));
        Ok(())
    }

    pub(crate) fn bus_eq(&self, name: &str) -> mlua::Result<Option<BusEq>> {
        Ok(self.bus(name)?.eq)
    }

    pub(crate) fn bus_compressor(&self, name: &str) -> mlua::Result<Option<BusCompressor>> {
        Ok(self.bus(name)?.compressor)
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
                let mut eq = self.staged(&id).0.unwrap_or_default();
                for (field, value) in fields {
                    *eq_field(&mut eq, &field).ok_or_else(|| {
                        mlua::Error::runtime(format!("Unknown EQ field {field:?}"))
                    })? = value as f32;
                }
                eq.validate().map_err(refused)?;
                Some(eq)
            }
        };
        self.writes
            .borrow_mut()
            .bus_edits
            .push((id, BusEdit::Eq(eq)));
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
                let mut compressor = self.staged(&id).1.unwrap_or_default();
                for (field, value) in fields {
                    *compressor_field(&mut compressor, &field).ok_or_else(|| {
                        mlua::Error::runtime(format!("Unknown compressor field {field:?}"))
                    })? = value as f32;
                }
                compressor.validate().map_err(refused)?;
                Some(compressor)
            }
        };
        self.writes
            .borrow_mut()
            .bus_edits
            .push((id, BusEdit::Compressor(compressor)));
        Ok(())
    }
}
