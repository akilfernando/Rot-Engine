//! CPU-only scene preparation that may run before the owning Lua thread installs a scene.
use super::*;
use crate::addressed::{Addressed, Joined};
use rot_scene::SceneDrawFrame;

/// Validated, immutable scene data that can be prepared on a loading thread.
pub struct PreparedComponentScene {
    pub(super) scene: Arc<ComponentScene>,
    pub(super) revision: u64,
    pub(super) hierarchy: Arc<ObjectHierarchy>,
    pub(super) indices: Arc<HashMap<String, usize>>,
    pub(super) draw_plan: Arc<ComponentDrawPlan>,
    pub(super) authoring: Arc<Authoring>,
    pub(super) local: Arc<Vec<Transform>>,
    pub(super) world: Arc<Vec<DMat4>>,
    pub(super) rotations: Arc<Vec<DQuat>>,
    pub(super) draw_frame: SceneDrawFrame,
    /// What of the scene is there only because it has an address.
    pub(super) joined: Arc<Joined>,
}

impl PreparedComponentScene {
    pub fn new(scene: Arc<ComponentScene>, revision: u64) -> Result<Self, Diagnostic> {
        let hierarchy = validated_hierarchy(&scene)?;
        let indices = object_indices(&scene);
        let draw_plan = component_draw_plan(&scene, &hierarchy, &indices, revision)?;
        let authoring = Arc::new(scene.authoring_snapshot(&hierarchy));
        let local: Arc<Vec<Transform>> = Arc::new(
            scene
                .objects
                .iter()
                .map(|object| object.transform.clone())
                .collect(),
        );
        let (world, rotations) = world_transforms(&scene, &hierarchy, &local)?;
        let draw_frame = initial_draw_frame(&scene, &draw_plan, &world, &rotations)?;
        Ok(Self {
            scene,
            revision,
            hierarchy,
            indices,
            draw_plan,
            authoring,
            local,
            world,
            rotations,
            draw_frame,
            joined: Arc::default(),
        })
    }

    /// The same for a game whose scenes can load `addressed` assets, which
    /// is what the engine is given with [`Engine::set_addressed`]. `kept` is
    /// what [`crate::KeptObjects::carry_into`] gave for this scene.
    pub fn with_addressed(
        scene: Arc<ComponentScene>,
        revision: u64,
        addressed: Option<&Addressed>,
        kept: Option<&crate::KeptArrival>,
    ) -> Result<Self, Diagnostic> {
        let Some(addressed) = addressed else {
            return Self::new(scene, revision);
        };
        let mut scene = Arc::unwrap_or_clone(scene);
        let none = Joined::default();
        let joined = addressed.join(&mut scene, kept.map_or(&none, |kept| &kept.joined));
        Ok(Self {
            joined: Arc::new(joined),
            ..Self::new(Arc::new(scene), revision)?
        })
    }

    /// The scene without the prefabs that are there for their address: what
    /// it needs in memory at all times.
    pub fn held_scene(&self) -> ComponentScene {
        let mut scene = ComponentScene::clone(&self.scene);
        let own = |id: &String| !self.joined.prefabs.contains(id);
        scene.runtime_prefabs.retain(|id, _| own(id));
        scene
    }

    /// The scene without the documents that are there for their address.
    pub fn own_scene(&self) -> ComponentScene {
        let mut scene = ComponentScene::clone(&self.scene);
        self.joined.leave(&mut scene);
        scene
    }

    pub fn scene(&self) -> &Arc<ComponentScene> {
        &self.scene
    }

    pub fn authoring(&self) -> &Arc<Authoring> {
        &self.authoring
    }

    pub fn initial_frame(&self) -> &SceneDrawFrame {
        &self.draw_frame
    }
}

pub(super) fn validated_hierarchy(
    scene: &ComponentScene,
) -> Result<Arc<ObjectHierarchy>, Diagnostic> {
    scene.validate().map(Arc::new).map_err(invalid_authoring)
}

pub(super) fn object_indices(scene: &ComponentScene) -> Arc<HashMap<String, usize>> {
    Arc::new(
        scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.clone(), index))
            .collect(),
    )
}

pub(super) fn component_draw_plan(
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
    indices: &HashMap<String, usize>,
    revision: u64,
) -> Result<Arc<ComponentDrawPlan>, Diagnostic> {
    // Play's plan keeps authored Sorting Orders; `SpriteRuntime` adds the
    // project's Sorting Layers to the table each published frame draws.
    ComponentDrawPlan::new(scene, hierarchy, indices, revision, &Default::default())
        .map(Arc::new)
        .map_err(invalid_authoring)
}

/// The plan with the ground its Path Meshes follow, from the project's
/// meshes, which a scene prepared ahead of time does not know.
pub(super) fn grounded_plan(
    plan: Arc<ComponentDrawPlan>,
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
    meshes: &crate::CollisionMeshes,
) -> Arc<ComponentDrawPlan> {
    if plan.follows_ground() {
        Arc::new(ComponentDrawPlan::clone(&plan).with_ground(scene, hierarchy, meshes))
    } else {
        plan
    }
}

type WorldTransforms = (Arc<Vec<DMat4>>, Arc<Vec<DQuat>>);

pub(super) fn world_transforms(
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
    local: &[Transform],
) -> Result<WorldTransforms, Diagnostic> {
    let mut world = Vec::with_capacity(local.len());
    let mut rotations = Vec::with_capacity(local.len());
    scene
        .resolve_world_matrices_into(hierarchy, local, &mut world)
        .map_err(invalid_output)?;
    scene.resolve_world_rotations_into(hierarchy, local, &mut rotations);
    Ok((Arc::new(world), Arc::new(rotations)))
}

pub(super) fn initial_draw_frame(
    scene: &ComponentScene,
    draw_plan: &ComponentDrawPlan,
    world: &[DMat4],
    rotations: &[DQuat],
) -> Result<SceneDrawFrame, Diagnostic> {
    draw_plan
        .build_frame(scene, world, rotations)
        .map_err(invalid_output)
}

fn invalid_authoring(error: rot_scene::SceneError) -> Diagnostic {
    diag(
        DiagnosticCode::InvalidAuthoring,
        Phase::Setup,
        &error.to_string(),
    )
}

fn invalid_output(error: rot_scene::SceneError) -> Diagnostic {
    diag(
        DiagnosticCode::InvalidOutput,
        Phase::Setup,
        &error.to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_initial_frame_is_reused_on_owner_thread() {
        let scene = Arc::new(
            ComponentScene::from_legacy(
                &rot_scene::Session::new(rot_scene::Scene::demo()).unwrap(),
            )
            .unwrap(),
        );
        let prepare = Arc::clone(&scene);
        let prepared = std::thread::spawn(move || PreparedComponentScene::new(prepare, 42))
            .join()
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(prepared.scene(), &scene));

        let mut engine = Engine::new(crate::Limits::default()).unwrap();
        let mut installed = engine
            .reset_prepared_component(&prepared, true, None)
            .unwrap();
        assert!(Arc::ptr_eq(
            &installed.draw_frame().snapshot(),
            &prepared.initial_frame().snapshot(),
        ));
        assert!(Arc::ptr_eq(
            &installed.component_scene_snapshot().unwrap(),
            &scene,
        ));
        assert!(Arc::ptr_eq(
            installed.authoring_snapshot(),
            prepared.authoring()
        ));

        let ordinary = engine
            .reset_component_with_gamepad(&scene, 42, true)
            .unwrap();
        assert_eq!(installed.world_matrices(), ordinary.world_matrices());
        assert_eq!(installed.scene().revision, ordinary.scene().revision);
        engine.step(&mut installed).unwrap();
        assert_eq!(installed.tick(), 1);
    }
}
