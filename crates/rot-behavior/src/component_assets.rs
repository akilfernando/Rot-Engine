//! The assets a scene loads by address, as its ticks see them: a tick has
//! what it tells the scripts of, and lets go of what nothing uses.
use super::*;
use crate::addressed::{named_by, Addressed, Joined};
use crate::asset_loads::LoadedAsset;
use crate::part_assets::HeldAssets;

/// `scene` with the documents of the assets that have an address. A scene
/// that was prepared has them already.
pub(super) fn scene_with(
    all: &Addressed,
    scene: &ComponentScene,
    prepared: Option<&PreparedComponentScene>,
    session: &mut crate::SceneSession,
) -> Arc<ComponentScene> {
    if let Some(prepared) = prepared {
        session.assets.joined = Arc::clone(&prepared.joined);
        return Arc::clone(&prepared.scene);
    }
    let mut own = scene.clone();
    session.assets.joined = Arc::new(all.join(&mut own, session.joined_with_kept()));
    Arc::new(own)
}

impl crate::SceneSession {
    /// The documents that kept objects brought from the scene before.
    pub(super) fn joined_with_kept(&self) -> &Joined {
        static NONE: std::sync::LazyLock<Joined> = std::sync::LazyLock::new(Joined::default);
        self.kept_joined().unwrap_or(&NONE)
    }
}

/// The meshes and clips a scene starts with.
pub(super) struct StartMeshes {
    pub(super) meshes: crate::CollisionMeshes,
    pub(super) clips: Arc<crate::Clips>,
    pub(super) held: HeldAssets,
}

impl Engine {
    /// The engine's own, and what came from the scene before.
    pub(super) fn start_meshes(&self, flow: &crate::scene_flow::SceneFlow) -> StartMeshes {
        let (mut meshes, mut clips) = (Arc::clone(&self.collision_meshes), Arc::clone(&self.clips));
        let mut held = HeldAssets::default();
        for content in flow.assets.loads.content() {
            held.take_in(content, &mut meshes, &mut clips);
        }
        StartMeshes {
            meshes,
            clips,
            held,
        }
    }

    /// Have what the next tick tells the scripts of.
    pub(super) fn plan_assets(&self, runtime: &mut Runtime) {
        let assets = &mut runtime.scene_flow.assets;
        let Some(world) = runtime.component_world.as_mut() else {
            return;
        };
        if assets.all.is_none() || !assets.plan(runtime.tick + 1) {
            return;
        }
        for content in assets.loads.content() {
            let (meshes, clips) = (&mut world.collision_meshes, &mut world.clips);
            world.parts.held.take_in(content, meshes, clips);
        }
        if let Some(session) = world.part_session() {
            session.meshes.replace(Arc::clone(&world.collision_meshes));
            session.assets.follow(&assets.loads);
        }
    }

    /// Take note of what a tick did with the assets, once it is committed.
    pub(super) fn settle_assets(&self, runtime: &mut Runtime) {
        let assets = &mut runtime.scene_flow.assets;
        let Some(world) = runtime.component_world.as_mut() else {
            return;
        };
        if assets.all.is_none() {
            return;
        }
        let session = world.part_session();
        let session = session.as_ref().map(|session| &session.assets);
        let waiting = || {
            let modules = world.modules.as_ref().map(|modules| modules.borrow());
            let waiting = modules.map(|modules| modules.coroutines.borrow().waiting_assets());
            waiting.unwrap_or_default()
        };
        let named = || {
            let swapped = world.visual_overrides.meshes.values();
            named_by(
                &world.scene,
                swapped.filter_map(|mesh| mesh.material.as_ref()),
            )
        };
        if assets.settle(session, waiting, named) {
            world.let_go(&assets.loads);
        }
    }
}

impl ComponentWorld {
    /// Hold what the tick at work read for the prefabs it placed.
    pub(super) fn take_in_brought(&mut self, session: &ObjectSession) {
        let brought = session.assets.brought();
        if brought.is_empty() {
            return;
        }
        for content in &brought {
            let (meshes, clips) = (&mut self.collision_meshes, &mut self.clips);
            self.parts.held.take_in(content, meshes, clips);
        }
        session.meshes.replace(Arc::clone(&self.collision_meshes));
    }
}

impl Runtime {
    /// What the scene has loaded by address, in the order of the addresses.
    pub fn loaded_assets(&self) -> Vec<LoadedAsset> {
        let assets = &self.scene_flow.assets;
        let all = assets.all.as_deref();
        all.map_or_else(Vec::new, |all| assets.loads.list(all).collect())
    }

    /// The files in memory that a load by address brought.
    pub fn loaded_content(&self) -> impl Iterator<Item = &Arc<crate::part_assets::PartContent>> {
        self.scene_flow.assets.loads.content()
    }
}
