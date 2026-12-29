use std::collections::BTreeMap;
use std::time::Instant;

use rot_scene::component_scene::{Component, ComponentScene, TransformCameraPose};
use rot_scene::{
    CameraBlend, ComponentDrawPlan, RuntimeVisualOverrides, SceneDrawFrame, SceneError,
};
use std::sync::Arc;

use super::component_runtime::ComponentWorld;

#[derive(Default)]
pub(super) struct CameraWrites {
    pub(super) priorities: BTreeMap<String, i32>,
    pub(super) enabled: BTreeMap<String, bool>,
    pub(super) fovs: BTreeMap<String, f32>,
    /// Clip planes and orthographic sizes, from `set_near_clip`,
    /// `set_far_clip` and `set_orthographic_size`.
    pub(super) lenses: BTreeMap<String, rot_scene::CameraLensOverride>,
    pub(super) switch: Option<CameraSwitch>,
    /// Follow camera aims. They change only the chase sample, never the
    /// scene, so they are not part of `is_empty`.
    pub(super) looks: BTreeMap<String, super::runtime_chase_camera::LookWrite>,
    /// `Camera:shake` calls in order. Like looks, they touch only the
    /// drawn view.
    pub(super) shakes: Vec<super::runtime_shake::ShakeWrite>,
}

impl CameraWrites {
    /// Whether the writes need the draw plan or frame rebuilt.
    pub(super) fn is_empty(&self) -> bool {
        self.priorities.is_empty()
            && self.enabled.is_empty()
            && self.fovs.is_empty()
            && self.lenses.is_empty()
            && self.switch.is_none()
    }

    pub(super) fn apply(&self, id: &str, priority: &mut i32, enabled: &mut bool) {
        if let Some(&value) = self.priorities.get(id) {
            *priority = value;
        }
        if let Some(&value) = self.enabled.get(id) {
            *enabled = value;
        }
    }
}

pub(super) struct CameraSwitch {
    pub(super) target: String,
    pub(super) seconds: f64,
}

pub(super) use rot_scene::raise_camera_priorities as raise_camera;

pub(super) struct CameraReload {
    pub(super) scene: Arc<ComponentScene>,
    pub(super) draw_plan: Arc<ComponentDrawPlan>,
    pub(super) overrides: RuntimeVisualOverrides,
    pub(super) draw: SceneDrawFrame,
}

impl CameraReload {
    pub(super) fn stage(
        writes: Option<&CameraWrites>,
        world: &ComponentWorld,
        revision: u64,
    ) -> Result<Option<Self>, SceneError> {
        let Some(writes) = writes.filter(|writes| !writes.is_empty()) else {
            return Ok(None);
        };
        let mut overrides = world.visual_overrides.as_ref().clone();
        overrides.camera_fovs.extend(writes.fovs.clone());
        merge_lenses(&mut overrides.camera_lenses, &writes.lenses);
        let (scene, draw_plan) = if writes.priorities.is_empty() && writes.enabled.is_empty() {
            (Arc::clone(&world.scene), Arc::clone(&world.draw_plan))
        } else {
            let mut scene = world.scene.as_ref().clone();
            for component in scene
                .objects
                .iter_mut()
                .flat_map(|object| &mut object.components)
            {
                if let Component::Camera { priority, .. } = &mut component.kind {
                    writes.apply(&component.id, priority, &mut component.enabled);
                }
            }
            let plan = ComponentDrawPlan::new(
                &scene,
                &world.hierarchy,
                &world.object_indices,
                revision,
                &Default::default(),
            )?
            .with_ground(&scene, &world.hierarchy, &world.collision_meshes);
            (Arc::new(scene), Arc::new(plan))
        };
        let draw = draw_plan.build_frame_with_overrides(
            &scene,
            &world.hierarchy,
            &world.world_matrices,
            &world.world_rotations,
            &overrides,
        )?;
        Ok(Some(Self {
            scene,
            draw_plan,
            overrides,
            draw,
        }))
    }
}

/// Put a tick's clip plane and size writes over the ones from earlier ticks.
pub(super) fn merge_lenses(
    into: &mut BTreeMap<String, rot_scene::CameraLensOverride>,
    writes: &BTreeMap<String, rot_scene::CameraLensOverride>,
) {
    for (id, lens) in writes {
        let entry = into.entry(id.clone()).or_default();
        entry.near = lens.near.or(entry.near);
        entry.far = lens.far.or(entry.far);
        entry.size = lens.size.or(entry.size);
        entry.path_position = lens.path_position.or(entry.path_position);
    }
}

pub(super) struct CameraPresentation {
    previous_id: String,
    previous_pose: TransformCameraPose,
    previous_blend: Option<CameraBlend>,
}

impl CameraPresentation {
    /// `areas` stages even without a switch or blend, since a Camera Area
    /// may switch cameras later in the tick.
    pub(super) fn stage(
        draw: &SceneDrawFrame,
        switch: Option<&CameraSwitch>,
        areas: bool,
    ) -> Option<Self> {
        if switch.is_none() && draw.camera_blend().is_none() && !areas {
            return None;
        }
        Some(Self {
            previous_id: draw.active_camera()?.component_id.clone(),
            previous_pose: draw.camera_pose()?,
            previous_blend: draw.camera_blend().cloned(),
        })
    }

    pub(super) fn commit(
        self,
        draw: &mut SceneDrawFrame,
        world: &ComponentWorld,
        switch: Option<&CameraSwitch>,
    ) {
        let now = Instant::now();
        let previous = self.previous_blend.filter(|blend| blend.in_progress(now));
        let pose = |id: &str| {
            draw.chase_camera_pose(id).or_else(|| {
                world
                    .draw_plan
                    .camera_pose(
                        id,
                        &world.world_matrices,
                        &world.world_rotations,
                        &world.visual_overrides,
                    )
                    .ok()
                    .flatten()
            })
        };
        let blend = (|| {
            let active = &draw.active_camera()?.component_id;
            let to = draw.camera_pose()?;
            let switch = switch.filter(|switch| &switch.target == active);
            if switch.is_some_and(|switch| switch.seconds == 0.0) {
                return None;
            }
            if active == &self.previous_id {
                return previous.map(|mut blend| {
                    blend.to = to;
                    if let Some(id) = blend.source_id.as_deref() {
                        blend.from = pose(id).unwrap_or(blend.from);
                    }
                    blend
                });
            }
            let switch = switch?;
            let (source_id, from) = if let Some(blend) = previous {
                // Mid-blend retargeting begins at the current image, where no
                // single camera represents the outgoing view.
                (None, blend.sample(now))
            } else {
                let from = pose(&self.previous_id).unwrap_or(self.previous_pose);
                (Some(self.previous_id), from)
            };
            Some(CameraBlend {
                source_id,
                from,
                to,
                started: now,
                seconds: switch.seconds,
            })
        })();
        draw.set_camera_blend(blend);
    }
}
