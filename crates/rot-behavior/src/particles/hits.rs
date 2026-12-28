//! Particle hits for scripts: a system whose object has a script with
//! `on_particle_hit` logs each hit while it steps, and the scripts hear
//! them before `on_update` of the next tick, in system order and then
//! particle order. A system whose object has no such script logs nothing.
use super::Contact;

/// Hits logged in one tick across a scene. Later ones that tick are
/// dropped and counted, and the Console says so once a Play.
pub(crate) const MAX_PARTICLE_HITS: usize = 4_096;

/// One particle hit, in world space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ParticleHit {
    /// The scene index of the emitting system's object.
    pub(crate) owner: usize,
    pub(crate) contact: Contact,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct HitLog {
    hits: Vec<ParticleHit>,
    /// Hits dropped over the cap this Play.
    dropped: u64,
    warned: bool,
}

impl HitLog {
    /// Forgets the last tick's hits; they have been heard.
    pub(super) fn begin_tick(&mut self) {
        self.hits.clear();
    }

    #[inline]
    pub(super) fn record(&mut self, owner: usize, contact: Contact) {
        if self.hits.len() == MAX_PARTICLE_HITS {
            self.dropped += 1;
            return;
        }
        self.hits.push(ParticleHit { owner, contact });
    }

    /// The last tick's hits, in the order scripts hear them.
    pub(crate) fn hits(&self) -> &[ParticleHit] {
        &self.hits
    }

    /// Hits dropped over the cap this Play.
    #[cfg(test)]
    pub(crate) fn dropped(&self) -> u64 {
        self.dropped
    }

    /// The Console warning, the first time hits were dropped.
    pub(super) fn take_warning(&mut self) -> Option<String> {
        (self.dropped != 0 && !self.warned).then(|| {
            self.warned = true;
            format!(
                "Particles hit more than {MAX_PARTICLE_HITS} times in one tick; \
                 on_particle_hit heard only the first {MAX_PARTICLE_HITS}."
            )
        })
    }
}
