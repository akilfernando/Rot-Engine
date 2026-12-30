//! Where a running scene's Wind Zones are, for the readers that have no draw
//! frame: the physics step and `host.wind.at`. Foliage and particles read the
//! same zones from the frame.
use std::sync::{Arc, Weak};

use glam::DMat4;
use rot_scene::component_scene::ComponentScene;
use rot_scene::wind::Wind;
use rot_scene::wind_zone::{WindField, WindZones};
use rot_scene::RuntimeVisualOverrides;

#[derive(Clone, Debug, Default)]
pub(crate) struct Air {
    scene: Weak<ComponentScene>,
    zones: WindZones,
}

impl Air {
    /// The wind now, from the scene's Wind and the seconds of the game's
    /// clock.
    pub(crate) fn field(
        &mut self,
        scene: &Arc<ComponentScene>,
        parents: &[Option<usize>],
        overrides: &RuntimeVisualOverrides,
        matrices: &[DMat4],
        (wind, time): (Wind, f32),
    ) -> WindField {
        if !std::ptr::eq(self.scene.as_ptr(), Arc::as_ptr(scene)) {
            self.zones = WindZones::of(scene);
            self.scene = Arc::downgrade(scene);
        }
        let own = |index: usize| {
            let set = overrides.object_enabled.get(&index).copied();
            set.unwrap_or(scene.objects[index].enabled)
        };
        let shown = |index| shown(parents, index, own);
        WindField::over(wind, &self.zones.placed(scene, shown, matrices), time)
    }
}

/// Whether an object and all above it are enabled; `own` tells of one alone.
pub(crate) fn shown(parents: &[Option<usize>], index: usize, own: impl Fn(usize) -> bool) -> bool {
    std::iter::successors(Some(index), |&index| parents[index]).all(own)
}
