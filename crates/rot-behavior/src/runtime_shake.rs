//! Camera shake in Play: `Camera:shake` calls start shakes on the committed
//! tick, they run on scaled simulation time, and each tick publishes the
//! sum for drawing only.
use super::component_runtime::ComponentWorld;
use rot_scene::camera_shake::{self, CameraShakeSample, Shake};
use rot_scene::SceneDrawFrame;
use std::collections::BTreeMap;
use std::sync::Arc;

/// One `Camera:shake` call.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ShakeWrite {
    pub(super) camera: Arc<str>,
    pub(super) strength: f64,
    pub(super) seconds: f64,
    pub(super) frequency: f64,
    pub(super) seed: Option<u64>,
}

/// Running shakes by camera component ID.
pub(super) type Shakes = BTreeMap<Arc<str>, Vec<Shake>>;

impl ComponentWorld {
    /// Start this tick's shakes at `now`, drop finished ones and publish
    /// what each camera draws with, scaled by the player's setting.
    pub(super) fn publish_shakes(
        &mut self,
        draw: &mut SceneDrawFrame,
        writes: &[ShakeWrite],
        tick: u64,
        now: f64,
        scale: f64,
    ) {
        if self.shakes.is_empty() && writes.is_empty() {
            return;
        }
        for (index, write) in writes.iter().enumerate() {
            let shakes = self.shakes.entry(Arc::clone(&write.camera)).or_default();
            if shakes.len() >= camera_shake::MAX_SHAKES {
                // Replace the one closest to its end.
                if let Some(oldest) = (0..shakes.len()).min_by(|&a, &b| {
                    let left = |shake: &Shake| shake.start + shake.seconds;
                    left(&shakes[a]).total_cmp(&left(&shakes[b]))
                }) {
                    shakes.remove(oldest);
                }
            }
            shakes.push(Shake {
                strength: write.strength,
                seconds: write.seconds,
                frequency: write.frequency,
                seed: write
                    .seed
                    .unwrap_or_else(|| camera_shake::seed(&write.camera, tick, index as u64)),
                start: now,
            });
        }
        let cameras = &self.draw_plan;
        self.shakes.retain(|id, shakes| {
            shakes.retain(|shake| !shake.done(now));
            !shakes.is_empty() && cameras.camera_exists(id)
        });
        let samples: Arc<[CameraShakeSample]> = self
            .shakes
            .iter()
            .filter_map(|(id, shakes)| {
                camera_shake::combine(shakes, now, scale).map(|shake| CameraShakeSample {
                    id: Arc::clone(id),
                    shake,
                })
            })
            .collect();
        draw.set_camera_shakes(samples);
    }
}
