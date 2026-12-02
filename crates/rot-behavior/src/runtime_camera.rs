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
    pub(super) switch: Option<CameraSwitch>,
}

impl CameraWrites {
    pub(super) fn is_empty(&self) -> bool {
        self.priorities.is_empty()
            && self.enabled.is_empty()
            && self.fovs.is_empty()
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

/// Raise `target` above every other gameplay camera, writing the priorities
/// that change into `priorities`. `cameras` lists each gameplay camera with
/// its committed priority; a value already in `priorities` replaces it.
/// Shared by `host.set_active_camera` and Timeline camera cuts.
pub(super) fn raise_camera<'a>(
    target: &str,
    cameras: impl Iterator<Item = (&'a str, i32)> + Clone,
    priorities: &mut BTreeMap<String, i32>,
) {
    let current = |priorities: &BTreeMap<String, i32>, id: &str, committed: i32| {
        priorities.get(id).copied().unwrap_or(committed)
    };
    let Some(committed) = cameras
        .clone()
        .find(|&(id, _)| id == target)
        .map(|(_, priority)| priority)
    else {
        return;
    };
    let target_priority = current(priorities, target, committed);
    let others = cameras.filter(|&(id, _)| id != target);
    let other_max = others
        .clone()
        .map(|(id, priority)| current(priorities, id, priority))
        .max();
    let raised = match other_max {
        Some(max) if target_priority > max => target_priority,
        Some(i32::MAX) => {
            // If the signed range is exhausted, preserve the order and ties
            // among other cameras while making room at the top.
            let mut ranks = others
                .map(|(id, priority)| (current(priorities, id, priority), id))
                .collect::<Vec<_>>();
            ranks.sort_unstable();
            let mut rank = 0;
            let mut previous = None;
            for (priority, id) in ranks {
                if previous != Some(priority) {
                    rank += 1;
                    previous = Some(priority);
                }
                priorities.insert(id.to_owned(), rank);
            }
            rank + 1
        }
        Some(max) => max + 1,
        None => target_priority,
    };
    if raised != target_priority {
        priorities.insert(target.to_owned(), raised);
    }
}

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
            let plan =
                ComponentDrawPlan::new(&scene, &world.hierarchy, &world.object_indices, revision)?;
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

pub(super) struct CameraPresentation {
    previous_id: String,
    previous_pose: TransformCameraPose,
    previous_blend: Option<CameraBlend>,
}

impl CameraPresentation {
    pub(super) fn stage(draw: &SceneDrawFrame, switch: Option<&CameraSwitch>) -> Option<Self> {
        if switch.is_none() && draw.camera_blend().is_none() {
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
