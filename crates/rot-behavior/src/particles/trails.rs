//! Where trailed particles have just been, in storage sized once when trails
//! are switched on, and the ribbon points drawn from it.
use glam::{Mat4, Vec3};
use rot_scene::particles::{DrawTrailPoint, ParticleTrail};

const POINTS: usize = ParticleTrail::POINTS;
/// A particle without a trail.
pub(super) const NONE: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default)]
struct Ring {
    newest: u8,
    len: u8,
}

/// Every trail one system can hold at once.
#[derive(Clone, Debug)]
pub(super) struct Trails {
    settings: ParticleTrail,
    max_particles: u32,
    /// [`POINTS`] per slot: a position in the simulation space, and the
    /// particle's age when it was there.
    points: Vec<[f32; 4]>,
    rings: Vec<Ring>,
    free: Vec<u32>,
    /// Seconds of a particle's age between remembered points. Two fewer
    /// spaces than points, so the oldest point always reaches past the
    /// trail's time and the tail can be placed exactly at it.
    spacing: f64,
}

impl Trails {
    pub(super) fn new(settings: ParticleTrail, max_particles: u32) -> Self {
        let slots = max_particles.min(ParticleTrail::MAX_TRAILS);
        Self {
            settings,
            max_particles,
            points: vec![[0.0; 4]; slots as usize * POINTS],
            rings: vec![Ring::default(); slots as usize],
            free: (0..slots).rev().collect(),
            spacing: f64::from(settings.time) / (POINTS - 2) as f64,
        }
    }

    pub(super) fn matches(&self, settings: ParticleTrail, max_particles: u32) -> bool {
        self.settings == settings && self.max_particles == max_particles
    }

    /// Particles that can carry a trail at once.
    pub(super) fn slots(&self) -> usize {
        self.rings.len()
    }

    /// Bytes held for this system's trails.
    #[cfg(test)]
    pub(super) fn bytes(&self) -> usize {
        self.points.capacity() * size_of::<[f32; 4]>()
            + self.rings.capacity() * size_of::<Ring>()
            + self.free.capacity() * size_of::<u32>()
    }

    /// Frees every slot, keeping the storage.
    pub(super) fn clear(&mut self) {
        self.free.clear();
        self.free.extend((0..self.slots() as u32).rev());
    }

    /// A trail for a particle at `position`, or [`NONE`] when all are in use.
    pub(super) fn start(&mut self, position: Vec3, age: f64) -> u32 {
        let Some(slot) = self.free.pop() else {
            return NONE;
        };
        self.rings[slot as usize] = Ring { newest: 0, len: 1 };
        self.points[slot as usize * POINTS] = position.extend(age as f32).to_array();
        slot
    }

    /// The particle is gone; its trail goes with it.
    pub(super) fn end(&mut self, slot: u32) {
        if slot != NONE {
            self.free.push(slot);
        }
    }

    /// Remembers where a living particle is, once the spacing has passed.
    pub(super) fn record(&mut self, slot: u32, position: Vec3, age: f64) {
        if slot == NONE {
            return;
        }
        let base = slot as usize * POINTS;
        let ring = &mut self.rings[slot as usize];
        let newest = self.points[base + usize::from(ring.newest)][3];
        if age - f64::from(newest) < self.spacing {
            return;
        }
        ring.newest = ((usize::from(ring.newest) + 1) % POINTS) as u8;
        ring.len = (ring.len + 1).min(POINTS as u8);
        self.points[base + usize::from(ring.newest)] = position.extend(age as f32).to_array();
    }

    /// Appends one particle's ribbon, from the particle at `head` (world
    /// space) back to the tail. Points closer together than a thousandth
    /// of the width are dropped, so a particle at rest draws nothing.
    /// `to_world` places a local-space system's remembered points.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        slot: u32,
        head: Vec3,
        age: f64,
        size: f32,
        color: [f32; 4],
        to_world: Option<Mat4>,
        out: &mut Vec<DrawTrailPoint>,
    ) {
        let half_width = size * self.settings.width * 0.5;
        // Also refuses a width that is not a number.
        if slot == NONE || half_width.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            return;
        }
        if !head.is_finite() {
            return;
        }
        let time = f64::from(self.settings.time);
        let near = (half_width * 1e-3).max(1e-6);
        let mut kept = [(Vec3::ZERO, 0.0_f64); POINTS + 1];
        kept[0] = (head, 0.0);
        let mut count = 1;
        let mut keep = |point: Vec3, offset: f64| {
            if point.distance(kept[count - 1].0) > near {
                kept[count] = (point, offset);
                count += 1;
            }
        };
        let (mut previous, mut previous_offset) = (head, 0.0);
        let base = slot as usize * POINTS;
        let ring = self.rings[slot as usize];
        for step in 0..usize::from(ring.len) {
            let index = (usize::from(ring.newest) + POINTS - step) % POINTS;
            let [x, y, z, at] = self.points[base + index];
            let mut point = Vec3::new(x, y, z);
            if let Some(to_world) = to_world {
                point = to_world.transform_point3(point);
            }
            if !point.is_finite() {
                break;
            }
            let offset = age - f64::from(at);
            if offset >= time {
                // The tail sits exactly `time` behind the particle.
                let span = offset - previous_offset;
                let share = if span > 0.0 {
                    ((time - previous_offset) / span).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                keep(previous.lerp(point, share), time);
                break;
            }
            keep(point, offset);
            previous = point;
            previous_offset = offset;
        }
        if count < 2 {
            return;
        }
        let kept = &kept[..count];
        let mut last = Vec3::ZERO;
        for (index, &(position, offset)) in kept.iter().enumerate() {
            let along = if index == 0 {
                kept[0].0 - kept[1].0
            } else if index == count - 1 {
                kept[index - 1].0 - kept[index].0
            } else {
                kept[index - 1].0 - kept[index + 1].0
            };
            // Where the path doubles back, the neighbours meet: use the
            // step towards the particle instead.
            let mut tangent = along
                .try_normalize()
                .or_else(|| {
                    let before = kept[index.checked_sub(1)?].0;
                    (before - position).try_normalize()
                })
                .unwrap_or(last);
            // Keep the direction on the same side as the point before, so
            // the ribbon folds over where the particle turned back rather
            // than swapping its edges and twisting.
            if tangent.dot(last) < 0.0 {
                tangent = -tangent;
            }
            last = tangent;
            let fade = if self.settings.fade {
                (1.0 - offset / time).clamp(0.0, 1.0) as f32
            } else {
                1.0
            };
            out.push(DrawTrailPoint {
                position: position.to_array(),
                half_width: if index == 0 { -half_width } else { half_width },
                tangent: tangent.to_array(),
                fade,
                color,
            });
        }
    }
}
