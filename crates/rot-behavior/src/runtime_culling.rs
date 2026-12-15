//! Culling Layers in Play: every published frame carries each object's
//! layer, from its authored assignment or a committed `object:set_layer`,
//! so a camera that hides a layer leaves the object out on the next frame.
use super::component_runtime::ComponentWorld;
use rot_scene::camera_culling::{object_layers, ObjectLayers};
use rot_scene::physics_settings::PhysicsSettings;
use rot_scene::SceneDrawFrame;
use std::sync::Arc;

/// Layers resolved for one scene, plan, set of run-time assignments and
/// project settings, reused until one of them changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct CullingCache {
    key: Option<[usize; 5]>,
    layers: Option<Arc<ObjectLayers>>,
}

impl ComponentWorld {
    /// Give `frame` the objects' layers when a camera hides a layer.
    pub(super) fn publish_object_layers(
        &mut self,
        frame: &mut SceneDrawFrame,
        settings: &PhysicsSettings,
    ) {
        if !self.draw_plan.hides_layers() {
            self.culling = CullingCache::default();
            frame.set_object_layers(None);
            return;
        }
        let key = [
            Arc::as_ptr(&self.scene) as usize,
            self.scene.objects.len(),
            Arc::as_ptr(&self.draw_plan) as usize,
            self.layer_overrides
                .as_ref()
                .map_or(0, |layers| Arc::as_ptr(layers) as usize),
            std::ptr::from_ref(settings) as usize,
        ];
        if self.culling.key != Some(key) {
            self.culling = CullingCache {
                key: Some(key),
                layers: object_layers(&self.scene, settings, self.layer_overrides.as_deref()),
            };
        }
        frame.set_object_layers(self.culling.layers.clone());
    }
}

#[cfg(test)]
#[path = "runtime_culling_tests.rs"]
mod tests;
