//! Native flat-array runtime for `ComponentScene`, retiring projection caps.
use std::borrow::Cow;
use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU64;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3};
use rot_scene::component_scene::{
    AnimatorStart, Component, ComponentInstance, ComponentScene, ObjectHierarchy, ScriptFile,
    ScriptMovement,
};
use rot_scene::input::{
    ActionFrame, ActionValue, BindingCommand, CursorSettings, InputDevices, MousePosition,
    ValidatedActionFrame,
};
use rot_scene::{
    Ambient, Authoring, BackgroundColor, BehaviorSource, BindingTarget, BlendedPoseScratch,
    ComponentDrawPlan, DisplayProfile, Fog, OpaqueMaterial, PostProcess, PropertyValue,
    RuntimeVisualOverrides, Sky, Transform,
};

#[path = "component_prepared.rs"]
mod component_prepared;
pub use component_prepared::PreparedComponentScene;

use super::ai_controller::{AiRuntime, AiStage};
use super::animator::{
    self, AnimatorRuntimeSnapshot, LiveAnimatorParamPatch, ResolvedAnimatorMode,
    ResolvedComponentAnimation, RuntimeAnimatorState, RuntimeParamValue,
};
use super::animator_from_pose::{self, FromPose, Request as FromPoseRequest};
use super::component_topology::{ObjectSession, Population, TopologyEdits};
use super::lua_component::{
    self, CallbackContext, CallbackWrites, CoroutineScheduler, CurrentCallback, EventBus,
    Lifecycle, Module, ModuleProbe, Modules, ObjectLookup, ScriptCalls, SlotMeta,
};
use super::navigation::{NavAgentSlot, NavRuntime, NavTick};
use super::net_sync::{NetSyncRuntime, NetSyncTick, RelevanceTick};
use super::particles::{self, ParticleRuntime};
use super::physics::{CollisionLayers, LayerOverrides, PhysicsState};
use super::root_motion::{self, RootMotionWrites};
use super::runtime_camera::{CameraPresentation, CameraReload};
use super::runtime_chase_camera::LookInput;
use super::spatial::{
    collider_slot, collider_slots, world_collider_transform, ComponentColliderSlot,
};
use super::spatial_host::{kinematic_owner_component, ComponentQueryInput};
use super::sprite_animation::{self, SpriteRuntime};
use super::timeline::{TimelineRuntime, TimelineWrites};
use super::two_bone_ik::{PoseTick, TwoBoneIkRuntime};
use super::{
    audio, lifecycle, same_transform, BindingOutput, Diagnostic, DiagnosticCode, Engine, HostInput,
    Phase, ResolveSnapshot, Runtime, RuntimeState, GROUP_ROTATION_HOST_API_VERSION,
    KINEMATIC_HOST_API_VERSION, LIFECYCLE_HOST_API_VERSION, STATE_HOST_API_VERSION,
};
use rot_scene::physics_settings::{LayerAssignment, PhysicsSettings};

#[derive(Clone, Debug)]
pub(super) struct ComponentScriptSlot {
    pub(super) component_id: String,
    pub(super) owner_index: usize,
    pub(super) active: bool,
    pub(super) owner_id: String,
    pub(super) has_object_input: bool,
    pub(super) movement: ScriptMovement,
}

#[derive(Debug)]
struct ScratchPool<T>(RefCell<Vec<T>>);

impl<T> Default for ScratchPool<T> {
    fn default() -> Self {
        Self(RefCell::new(Vec::new()))
    }
}

impl<T> Clone for ScratchPool<T> {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl<T> ScratchPool<T> {
    fn take(&self) -> Vec<T> {
        std::mem::take(&mut *self.0.borrow_mut())
    }

    fn put(&self, vec: Vec<T>) {
        *self.0.borrow_mut() = vec;
    }

    fn clone_from(&self, slice: &[T]) -> Vec<T>
    where
        T: Clone,
    {
        let mut vec = self.take();
        if vec.len() == slice.len() {
            vec.clone_from_slice(slice);
        } else {
            vec.clear();
            vec.extend_from_slice(slice);
        }
        vec
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ComponentWorld {
    pub(crate) scene: Arc<ComponentScene>,
    pub(crate) hierarchy: Arc<ObjectHierarchy>,
    pub(crate) object_indices: Arc<HashMap<String, usize>>,
    pub(crate) local_transforms: Arc<Vec<Transform>>,
    pub(crate) visual_overrides: Arc<RuntimeVisualOverrides>,
    pub(crate) world_matrices: Arc<Vec<DMat4>>,
    pub(crate) world_rotations: Arc<Vec<DQuat>>,
    pub(crate) scripts: Vec<ComponentScriptSlot>,
    pub(crate) has_state_scripts: bool,
    modules: Option<Rc<RefCell<Modules>>>,
    lifecycle_pending: bool,
    pub(crate) animations: Arc<Vec<ResolvedComponentAnimation>>,
    pub(crate) animator_states: Vec<RuntimeAnimatorState>,
    pub(crate) authored_transforms: Arc<Vec<Transform>>,
    pose_scratch: RefCell<BlendedPoseScratch>,
    pub(crate) colliders: Arc<Vec<ComponentColliderSlot>>,
    pub(super) collision_meshes: super::CollisionMeshes,
    pub(super) clips: Arc<super::Clips>,
    pub(crate) physics: Option<Rc<RefCell<PhysicsState>>>,
    pub(crate) layer_overrides: Option<Arc<LayerOverrides>>,
    pub(crate) draw_plan: Arc<ComponentDrawPlan>,
    pub(super) particles: ParticleRuntime,
    pub(super) sprites: SpriteRuntime,
    pub(crate) nav: NavRuntime,
    pub(super) ai: AiRuntime,
    pub(crate) nav_agents: Arc<[NavAgentSlot]>,
    pub(crate) timeline: TimelineRuntime,
    pub(crate) net_sync: NetSyncRuntime,
    /// What is below and on each object, once another game's pose asked.
    kept_below: crate::net_reach::KeptBelow,
    /// Other games were in this one's session since the scene started, so
    /// what moves here may be their doing.
    pub(super) met_others: bool,
    pub(crate) predict: component_predict::PredictRuntime,
    pub(crate) two_bone_ik: TwoBoneIkRuntime,
    /// Bones scripts gave to physics.
    pub(crate) loose: Arc<super::loose_bones::LooseBones>,
    /// Where the scene's Wind Zones are.
    pub(crate) air: super::wind_air::Air,
    pub(crate) audio_emitters: Option<Arc<BTreeMap<String, usize>>>,
    audio_requests: Option<audio::CueRequests>,
    spare_local: ScratchPool<Transform>,
    spare_world: ScratchPool<DMat4>,
    spare_rotations: ScratchPool<DQuat>,
    /// Running camera shakes by camera component ID.
    pub(super) shakes: super::runtime_shake::Shakes,
    /// Objects' layers last published for Culling Layers.
    pub(super) culling: super::runtime_culling::CullingCache,
    /// The Camera Area holding its target, shown over every priority.
    pub(super) camera_area: super::runtime_camera_area::AreaState,
    /// Cameras whose Path is missing or too short, warned about once.
    pub(super) path_warnings: super::runtime_path_camera::PathWarnings,
    /// Target Groups' members for this Play and where they were this tick.
    pub(super) target_groups: super::target_group::TargetGroups,
    /// The World Parts, and what this tick does to them.
    parts: component_parts::WorldParts,
}

impl Runtime {
    /// Each enabled Sprite Renderer's live cell, as of the last tick.
    pub fn sprite_states(&self) -> Option<Arc<crate::SpriteStates>> {
        self.component_world.as_ref()?.sprites.states()
    }

    /// Current local state IDs of the active AI Controllers in Play.
    pub fn ai_controller_states(&self) -> BTreeMap<String, String> {
        self.component_world
            .as_ref()
            .map_or_else(BTreeMap::new, |world| world.ai.snapshots())
    }

    /// Running node and blackboard of each active Behavior Tree in Play.
    pub fn behavior_tree_states(&self) -> BTreeMap<String, crate::BehaviorTreeSnapshot> {
        self.component_world
            .as_ref()
            .map_or_else(BTreeMap::new, |world| {
                world.ai.trees.snapshots(&world.scene)
            })
    }

    /// Live snapshot of all enabled `Animator` components for `Play Values` inspection.
    pub fn animator_snapshots(&self) -> Vec<AnimatorRuntimeSnapshot> {
        let Some(world) = &self.component_world else {
            return Vec::new();
        };
        world
            .animations
            .iter()
            .zip(&world.animator_states)
            .map(|(resolved, state)| animator::snapshot_for(resolved, state))
            .collect()
    }
}

struct RebuiltPopulation {
    scene: Arc<ComponentScene>,
    hierarchy: Arc<ObjectHierarchy>,
    object_indices: Arc<HashMap<String, usize>>,
    local: Arc<Vec<Transform>>,
    world: Vec<DMat4>,
    rotations: Vec<DQuat>,
    colliders: Arc<Vec<ComponentColliderSlot>>,
    /// Objects put elsewhere than `local` was given, as another game had a
    /// part in where they were and nothing could stand there.
    held: Vec<(String, crate::predict_net::Place)>,
    draw_plan: Arc<ComponentDrawPlan>,
    draw: rot_scene::SceneDrawFrame,
    lookup: Rc<ObjectLookup>,
    visual_overrides: Arc<RuntimeVisualOverrides>,
    remap: Option<Vec<Option<usize>>>,
    kinematic_owner: Option<super::KinematicOwner>,
    spawned_animations: Vec<ResolvedComponentAnimation>,
    spawned_animator_states: Vec<RuntimeAnimatorState>,
    spawned_scripts: Option<SpawnedScripts>,
    /// Scripts added or removed components.
    components_changed: bool,
}

impl RebuiltPopulation {
    fn install(
        mut self,
        world: &mut ComponentWorld,
        mut modules: Option<&mut Modules>,
        engine: &Engine,
        animation_starts: &mut Vec<Option<u64>>,
    ) -> rot_scene::SceneDrawFrame {
        let mut rebuild_batch = false;
        for (index, slot) in world.scripts.iter_mut().enumerate() {
            let owner = self.object_indices.get(&slot.owner_id).copied();
            let active = owner.is_some_and(|index| self.hierarchy.effectively_enabled[index]);
            rebuild_batch |= slot.active != active || owner != Some(slot.owner_index);
            slot.active = active;
            if let Some(owner) = owner {
                slot.owner_index = owner;
            } else if slot.owner_index != usize::MAX {
                slot.owner_index = usize::MAX;
                // A World Part brings the same objects again: what is left of
                // this one must not be taken for theirs.
                if modules.as_deref().is_some_and(|modules| {
                    modules.lookup.session.parts.owner(&slot.owner_id).is_some()
                }) {
                    slot.owner_id.clear();
                    slot.component_id.clear();
                }
                let modules = modules.as_deref_mut().expect("script slots have modules");
                modules.instances[index] = None;
                Rc::make_mut(&mut modules.host_per_slot)[index] = None;
                modules.calls.clear(index);
                modules.events.borrow_mut().prune_module(index);
                modules.coroutines.borrow_mut().prune_module(index);
            }
        }
        if let Some(remap) = &self.remap {
            let mut keep_animators = Vec::with_capacity(world.animations.len());
            for animation in Arc::make_mut(&mut world.animations) {
                keep_animators.push(self.object_indices.get(&animation.object_id).is_some_and(
                    |&index| {
                        self.scene.objects[index]
                            .components
                            .iter()
                            .any(|component| component.id == animation.component_id)
                    },
                ));
                animation.remap_objects(remap);
            }
            for state in &mut world.animator_states {
                if let Some(from_pose) = &mut state.from_pose {
                    from_pose.remap(remap);
                }
            }
            retain_animation_rows(Arc::make_mut(&mut world.animations), &keep_animators);
            retain_animation_rows(&mut world.animator_states, &keep_animators);
            if !animation_starts.is_empty() {
                retain_animation_rows(animation_starts, &keep_animators);
            }
            let old = &world.authored_transforms;
            if !old.is_empty() {
                world.authored_transforms = Arc::new(
                    old.iter()
                        .zip(remap)
                        .filter(|(_, mapped)| mapped.is_some())
                        .map(|(transform, _)| transform.clone())
                        .collect(),
                );
            }
            if let Some(emitters) = &world.audio_emitters {
                world.audio_emitters = Some(Arc::new(
                    emitters
                        .iter()
                        .filter_map(|(id, &index)| {
                            remap
                                .get(index)
                                .copied()
                                .flatten()
                                .map(|index| (id.clone(), index))
                        })
                        .collect(),
                ));
            }
        }
        // A script switched these Animators off: they stop posing.
        let keep_animators: Vec<bool> = world
            .animations
            .iter()
            .map(|animation| animator_enabled(&self.scene, &self.object_indices, animation))
            .collect();
        if keep_animators.contains(&false) {
            retain_animation_rows(Arc::make_mut(&mut world.animations), &keep_animators);
            retain_animation_rows(&mut world.animator_states, &keep_animators);
            if !animation_starts.is_empty() {
                retain_animation_rows(animation_starts, &keep_animators);
            }
        }
        if !world.loose.is_empty() {
            let animations = Arc::clone(&world.animations);
            Arc::make_mut(&mut world.loose).remap(
                self.remap.as_deref(),
                (&self.scene, &self.hierarchy),
                |id| animations.iter().any(|row| row.component_id == id),
            );
        }
        if !self.spawned_animations.is_empty() {
            Arc::make_mut(&mut world.animations)
                .extend(std::mem::take(&mut self.spawned_animations));
            world
                .animator_states
                .extend(std::mem::take(&mut self.spawned_animator_states));
            animation_starts.resize(world.animations.len(), None);
        }
        if world
            .animations
            .iter()
            .any(ResolvedComponentAnimation::has_state_machine)
        {
            let authored = Arc::make_mut(&mut world.authored_transforms);
            authored.extend(
                self.scene.objects[authored.len()..]
                    .iter()
                    .map(|object| object.transform.clone()),
            );
        }
        if let Some(spawned) = self.spawned_scripts.take() {
            spawned.install(world, modules.as_deref_mut().expect("spawns have modules"));
            rebuild_batch = true;
        }
        let Some(modules) = modules else {
            return self.install_without_scripts(world);
        };
        if rebuild_batch {
            modules.batch =
                lua_component::BatchState::try_build(engine, &modules.instances, &world.scripts)
                    .ok()
                    .flatten();
        }
        if let Some(batch) = &modules.batch {
            batch.resync_poses.set(true);
        }
        modules.lookup = Rc::clone(&self.lookup);
        self.install_without_scripts(world)
    }

    fn install_without_scripts(self, world: &mut ComponentWorld) -> rot_scene::SceneDrawFrame {
        world.take_in_brought(&self.lookup.session);
        world
            .two_bone_ik
            .sync(&self.scene, &self.hierarchy, &self.object_indices);
        world.lifecycle_pending = false;
        world.sync_ai(
            &self.scene,
            &self.hierarchy,
            &self.object_indices,
            Arc::clone(&self.lookup.nav_agents),
        );
        world.scene = self.scene;
        world.timeline.sync(&world.scene);
        world.target_groups.sync(&world.scene);
        world.parts.sync(&world.scene);
        world.hierarchy = self.hierarchy;
        world.object_indices = self.object_indices;
        if let Some(layers) = &mut world.layer_overrides {
            Arc::make_mut(layers).retain(|id, _| world.object_indices.contains_key(id));
        }
        world.local_transforms = self.local;
        world.world_matrices = Arc::new(self.world);
        world.world_rotations = Arc::new(self.rotations);
        world.colliders = self.colliders;
        world.draw_plan = self.draw_plan;
        world.visual_overrides = self.visual_overrides;
        self.draw
    }
}

/// Whether an Animator's component is still present and enabled.
/// How much of a pose solved over its Animator an object takes while that
/// Animator blends from a captured pose; 1 otherwise.
fn animators_ease(states: &[RuntimeAnimatorState]) -> impl Fn(usize) -> f64 + '_ {
    |object| {
        states
            .iter()
            .filter_map(|state| state.from_pose.as_ref())
            .find(|from_pose| from_pose.holds(object))
            .map_or(1.0, FromPose::alpha)
    }
}

fn animator_enabled(
    scene: &ComponentScene,
    indices: &HashMap<String, usize>,
    animation: &ResolvedComponentAnimation,
) -> bool {
    indices.get(&animation.object_id).is_some_and(|&index| {
        scene.objects[index]
            .components
            .iter()
            .any(|component| component.id == animation.component_id && component.enabled)
    })
}

impl ComponentWorld {
    /// What scripts made: of the game's own accord, and for other games.
    #[cfg(test)]
    pub(crate) fn runtime_rows(&self) -> [usize; 2] {
        let modules = self.modules.as_ref().unwrap().borrow();
        modules.lookup.session.runtime_rows(&self.scene)
    }

    /// What Audio Source occlusion rays read this tick.
    fn sound_walls<'a>(
        &'a self,
        physics: Option<&'a PhysicsState>,
    ) -> crate::audio_motion::Walls<'a> {
        crate::audio_motion::Walls {
            physics,
            parents: &self.hierarchy.parents,
            world: &self.world_matrices,
            object_indices: &self.object_indices,
            plan: &self.draw_plan,
        }
    }
}

#[cfg(test)]
impl ComponentWorld {
    /// Whether scripts may not move an object's Transform.
    pub(crate) fn protected(&self, index: usize) -> bool {
        self.modules.as_ref().is_some_and(|modules| {
            modules
                .borrow()
                .lookup
                .raw_protections()
                .contains_key(&index)
        })
    }
}

fn retain_animation_rows<T>(rows: &mut Vec<T>, keep: &[bool]) {
    let mut keep = keep.iter().copied();
    rows.retain(|_| keep.next().expect("one mask row per animation"));
}

impl ComponentWorld {
    /// The running scripts' modules, once Play has started them.
    pub(crate) fn modules(&self) -> Option<&Rc<RefCell<Modules>>> {
        self.modules.as_ref()
    }

    fn sync_ai(
        &mut self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        object_indices: &HashMap<String, usize>,
        nav_agents: Arc<[NavAgentSlot]>,
    ) {
        self.ai.sync(
            &self.scene,
            scene,
            hierarchy,
            object_indices,
            &nav_agents,
            &mut self.nav,
        );
        self.nav_agents = nav_agents;
    }

    pub(crate) fn is_static(&self) -> bool {
        self.scripts.is_empty()
            && self.animations.is_empty()
            && self.timeline.is_empty()
            && self.ai.is_empty()
            && self.two_bone_ik.is_empty()
            && !self
                .physics
                .as_ref()
                .is_some_and(|p| p.borrow().has_simulation() || p.borrow().holds_breaks())
    }

    /// Lay the Timelines' screen fade on the draw frame, after a tick, and
    /// what stands in front of its Canvases in the world.
    fn publish_fade(&self, frame: &mut rot_scene::SceneDrawFrame) {
        if let Some(canvases) = frame.ui_world().cloned() {
            let physics = self.physics.as_ref().map(|physics| physics.borrow());
            frame.set_ui_blocker(physics.and_then(|physics| physics.ui_blocker(&canvases)));
        }
        frame.set_screen_fade(self.timeline.screen_fade(&self.scene, |owner| {
            self.visual_overrides
                .object_enabled
                .get(&owner)
                .copied()
                .unwrap_or(self.hierarchy.effectively_enabled[owner])
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn publish_particles(
        &mut self,
        frame: &mut rot_scene::SceneDrawFrame,
        logs: &mut Vec<crate::ScriptLog>,
        dt: f64,
        time: f64,
        wind: rot_scene::wind::Wind,
        commands: &[particles::Command],
        sprite_commands: &[sprite_animation::Command],
        hit_listeners: &[usize],
    ) {
        // Sprite cells and animated tiles advance beside particles on every
        // path; tiles take their frame from game time.
        let sprites = self
            .sprites
            .advance(&self.scene, &self.hierarchy, dt, time, sprite_commands);
        frame.set_sprites(sprites.or_else(|| self.draw_plan.sprites().cloned()));
        // Colliding systems cast each particle's step against solid colliders.
        let physics = self.physics.as_ref().map(|physics| physics.borrow());
        let collide = |from: glam::Vec3, to: glam::Vec3| {
            particles::particle_contact(physics.as_ref()?, from, to)
        };
        let zones = frame.hierarchy().map_or(&[][..], |draw| draw.wind_zones());
        let field = (self.particles.feels_wind(&self.scene, &self.hierarchy))
            .then(|| rot_scene::wind_zone::WindField::over(wind, zones, time as f32));
        frame.set_particles(self.particles.advance(
            &self.scene,
            &self.hierarchy,
            &self.world_matrices,
            dt,
            commands,
            physics.is_some().then_some(&collide),
            field.as_ref(),
            hit_listeners,
        ));
        if let Some(message) = self.particles.take_warning() {
            logs.push(crate::ScriptLog {
                binding_id: String::new(),
                object_id: String::new(),
                level: crate::ScriptLogLevel::Warning,
                message,
                location: None,
            });
        }
    }

    fn query_snapshot(&self) -> ComponentQueryInput {
        ComponentQueryInput {
            colliders: Arc::clone(&self.colliders),
            local: Arc::clone(&self.local_transforms),
            world: Arc::clone(&self.world_matrices),
            rotations: Arc::clone(&self.world_rotations),
            hierarchy: Arc::clone(&self.hierarchy),
        }
    }

    pub(super) fn resolve_staged_transforms(
        &self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        colliders: &[ComponentColliderSlot],
        draw_plan: &ComponentDrawPlan,
        local: &[Transform],
        overrides: &RuntimeVisualOverrides,
    ) -> Result<(Vec<DMat4>, Vec<DQuat>, rot_scene::SceneDrawFrame), Diagnostic> {
        let mut world = self.spare_world.take();
        world.reserve(local.len().saturating_sub(world.len()));
        let mut rotations = self.spare_rotations.take();
        rotations.reserve(local.len().saturating_sub(rotations.len()));
        scene
            .resolve_world_matrices_and_rotations_into(hierarchy, local, &mut world, &mut rotations)
            .map_err(invalid_commit)?;
        validate_component_colliders(
            scene,
            colliders,
            local,
            &world,
            &rotations,
            &hierarchy.parents,
            Phase::Commit,
        )?;
        let draw = draw_plan
            .build_frame_with_overrides(scene, hierarchy, &world, &rotations, overrides)
            .map_err(invalid_commit)?;
        Ok((world, rotations, draw))
    }

    /// Enter the requested state from the pose last drawn, leaving that
    /// pose in `local`.
    fn play_from_pose(
        &self,
        animation: &ResolvedComponentAnimation,
        state: &mut RuntimeAnimatorState,
        request: FromPoseRequest,
        (scene, hierarchy): (&ComponentScene, &ObjectHierarchy),
        drawn_index: impl Fn(usize) -> Option<usize>,
        local: &mut [Transform],
    ) -> Result<(), Diagnostic> {
        let entry = match &animation.mode {
            ResolvedAnimatorMode::StateMachine(machine) => machine.entry_state,
            ResolvedAnimatorMode::SingleClip { .. } => 0,
        };
        animator::apply_play_state(state, request.state.unwrap_or(entry), 0.0);
        let drawn = animator_from_pose::Drawn {
            local: &self.local_transforms,
            parents: &self.hierarchy.parents,
        };
        let from_pose = animator_from_pose::begin(
            animation,
            request.seconds,
            (scene, hierarchy),
            &drawn,
            drawn_index,
            local,
            |local| {
                let authored: Vec<_> = scene
                    .objects
                    .iter()
                    .map(|object| object.transform.clone())
                    .collect();
                sample_initial_animations(
                    std::slice::from_ref(animation),
                    std::slice::from_ref(state),
                    &authored,
                    local,
                )
            },
        )?;
        state.from_pose = from_pose;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn rebuild_population(
        &self,
        engine: &mut Engine,
        edits: TopologyEdits,
        scene_with_enabled: Option<Cow<'_, ComponentScene>>,
        local: &[Transform],
        overrides: &RuntimeVisualOverrides,
        authoring: &Authoring,
        session: &Rc<ObjectSession>,
        slots: &Arc<Vec<SlotMeta>>,
        revision: u64,
        from_pose: &BTreeMap<String, FromPoseRequest>,
        placed: impl FnOnce() -> Vec<crate::net_reach::Placed>,
    ) -> Result<Option<RebuiltPopulation>, Diagnostic> {
        let base_scene = scene_with_enabled.as_deref().unwrap_or(&self.scene);
        let base_hierarchy = if scene_with_enabled.is_some() {
            Arc::new(
                base_scene
                    .validate()
                    .map_err(|error| topology_diagnostic(authoring, "", &error.to_string()))?,
            )
        } else {
            Arc::clone(&self.hierarchy)
        };
        let population = edits
            .materialize(
                base_scene,
                &base_hierarchy,
                &self.object_indices,
                local,
                session,
            )
            .map_err(|(binding, message)| topology_diagnostic(authoring, &binding, &message))?;
        let (scene, mut local, origins, changed_by) = match (population, scene_with_enabled) {
            (
                Some(Population {
                    scene,
                    local,
                    origins,
                    changed_by,
                }),
                _,
            ) => (scene, local, origins, changed_by),
            (None, Some(scene)) => (
                scene.into_owned(),
                local.to_vec(),
                Vec::new(),
                String::new(),
            ),
            (None, None) => return Ok(None),
        };
        let components_changed = !changed_by.is_empty();
        let origin = origins
            .last()
            .map_or(changed_by.as_str(), |(_, binding)| binding.as_str());
        let invalid = |error: rot_scene::SceneError| {
            topology_diagnostic(authoring, origin, &error.to_string())
        };
        let hierarchy = Arc::new(scene.validate().map_err(invalid)?);
        let object_indices: Arc<HashMap<String, usize>> = Arc::new(
            scene
                .objects
                .iter()
                .enumerate()
                .map(|(index, object)| (object.id.clone(), index))
                .collect(),
        );
        let remap = (scene.objects.len() < self.scene.objects.len()
            || self
                .scene
                .objects
                .iter()
                .zip(&scene.objects)
                .any(|(old, new)| old.id != new.id))
        .then(|| {
            self.scene
                .objects
                .iter()
                .map(|object| object_indices.get(&object.id).copied())
                .collect::<Vec<_>>()
        });
        let mut animated_objects = HashSet::new();
        for animation in self.animations.iter() {
            if !animator_enabled(&scene, &object_indices, animation) {
                continue;
            }
            animation.for_each_target_index(|index| {
                if let Some(index) = remap.as_ref().map_or(Some(index), |remap| remap[index]) {
                    animated_objects.insert(index);
                }
            });
        }
        let first_added = origins
            .first()
            .map_or(scene.objects.len(), |(range, _)| range.start);
        let added = first_added..scene.objects.len();
        let (meshes, clips) = session
            .assets
            .with_brought(&self.collision_meshes, &self.clips);
        let held = (&meshes, clips.as_ref());
        let (mut spawned_animations, mut spawned_animator_states, new_animated) =
            engine.resolve_animators(held, &scene, &hierarchy, &object_indices, added.clone())?;
        animated_objects.extend(new_animated);
        // Animators a script switched back on start again from their start.
        let switched_on = switched_on_animators(&self.scene, &scene, &self.animations);
        for owner in switched_on.iter().map(|(owner, _)| *owner) {
            let (animations, states, animated) = engine.resolve_animators(
                held,
                &scene,
                &hierarchy,
                &object_indices,
                owner..owner + 1,
            )?;
            for (animation, state) in animations.into_iter().zip(states) {
                if switched_on.contains(&(owner, animation.component_id.clone())) {
                    spawned_animations.push(animation);
                    spawned_animator_states.push(state);
                }
            }
            animated_objects.extend(animated);
        }
        let spawned_scripts = SpawnedScripts::prepare(
            engine,
            self,
            &scene,
            &hierarchy,
            &object_indices,
            &animated_objects,
            session,
            slots,
            authoring,
            added,
        )?;
        let kinematic =
            kinematic_owner_component(&scene, &hierarchy, &object_indices, &animated_objects)
                .map_err(|error| topology_diagnostic(authoring, origin, &error))?;
        let mut colliders = Vec::new();
        for (owner, object) in scene.objects.iter().enumerate() {
            if hierarchy.effectively_enabled[owner] {
                colliders.extend(
                    object
                        .components
                        .iter()
                        .flat_map(|component| collider_slot(owner, &object.id, component)),
                );
            }
        }
        if kinematic.is_some() && !origins.is_empty() {
            let script_owners: HashSet<_> = self
                .scripts
                .iter()
                .filter(|slot| slot.has_object_input)
                .filter_map(|slot| object_indices.get(&slot.owner_id).copied())
                .chain(spawned_scripts.iter().flat_map(|spawned| {
                    spawned
                        .entries
                        .iter()
                        .filter(|(_, slot, _)| slot.has_object_input)
                        .map(|(_, slot, _)| slot.owner_index)
                }))
                .collect();
            let mut driven = vec![false; scene.objects.len()];
            for &index in &hierarchy.order {
                driven[index] = script_owners.contains(&index)
                    || animated_objects.contains(&index)
                    || hierarchy.parents[index].is_some_and(|parent| driven[parent]);
            }
            let first_added = origins[0].0.start;
            if let Some(blocker) = colliders.iter().find(|slot| {
                slot.owner_index >= first_added
                    && driven[slot.owner_index]
                    && slot.collider.role == rot_scene::ColliderRole::Blocker
            }) {
                let binding = origins
                    .iter()
                    .find(|(range, _)| range.contains(&blocker.owner_index))
                    .expect("spawn origin")
                    .1
                    .as_str();
                return Err(topology_diagnostic(
                    authoring,
                    binding,
                    &format!(
                        "cannot spawn kinematic blocker {:?} under a moving object",
                        blocker.owner_id
                    ),
                ));
            }
        }
        let mut protections = kinematic.as_ref().map_or_else(HashMap::new, |owner| {
            owner.protected_component_transforms(authoring, &object_indices, &hierarchy, &colliders)
        });
        protections.extend(
            animated_objects
                .iter()
                .map(|&index| (index, "an Animator controls this Transform".into())),
        );
        protections.extend(
            TwoBoneIkRuntime::new(&scene, &hierarchy, &object_indices)
                .protected()
                .map(|(index, why)| (index, why.into())),
        );
        protections.extend(super::physics::vehicle::wheel_protections(
            &scene, &hierarchy,
        ));
        let scene = Arc::new(scene);
        let lookup = Rc::new(ObjectLookup::new(
            Rc::clone(session),
            Arc::clone(&scene),
            &hierarchy,
            Arc::clone(&object_indices),
            protections,
            spawned_scripts
                .as_ref()
                .map_or_else(|| Arc::clone(slots), |spawned| Arc::clone(&spawned.slots)),
        ));
        let mut visual_overrides = overrides.clone();
        if let Some(remap) = &remap {
            visual_overrides.object_enabled = visual_overrides
                .object_enabled
                .iter()
                .filter_map(|(&index, &enabled)| remap[index].map(|next| (next, enabled)))
                .collect();
        }
        prune_visual_overrides(&mut visual_overrides, &lookup);

        if !spawned_animations.is_empty() {
            let authored: Vec<_> = scene
                .objects
                .iter()
                .map(|object| object.transform.clone())
                .collect();
            sample_initial_animations(
                &spawned_animations,
                &spawned_animator_states,
                &authored,
                &mut local,
            )?;
        }
        for (animation, state) in spawned_animations.iter().zip(&mut spawned_animator_states) {
            if let Some(request) = from_pose.get(&animation.component_id) {
                self.play_from_pose(
                    animation,
                    state,
                    *request,
                    (&scene, &hierarchy),
                    |index| self.object_indices.get(&scene.objects[index].id).copied(),
                    &mut local,
                )?;
            }
        }
        let colliders = Arc::new(colliders);
        let plan = OnceCell::new();
        let draw_plan = || {
            if let Some(plan) = plan.get() {
                return Ok(Arc::clone(plan));
            }
            // Sorting Layers join in the sprite table (`SpriteRuntime`).
            let made = ComponentDrawPlan::new(
                &scene,
                &hierarchy,
                &object_indices,
                revision,
                &Default::default(),
            )
            .map_err(invalid)?
            .with_ground(&scene, &hierarchy, &meshes);
            Ok::<_, Diagnostic>(Arc::clone(plan.get_or_init(|| Arc::new(made))))
        };
        let resolve = |local: &[Transform]| {
            let mut world = Vec::new();
            let mut rotations = Vec::new();
            scene
                .resolve_world_matrices_into(&hierarchy, local, &mut world)
                .map_err(invalid)?;
            scene.resolve_world_rotations_into(&hierarchy, local, &mut rotations);
            validate_component_colliders(
                &scene,
                &colliders,
                local,
                &world,
                &rotations,
                &hierarchy.parents,
                Phase::Commit,
            )
            .map_err(|error| topology_diagnostic(authoring, origin, &error.message))?;
            let plan = draw_plan()?;
            let draw = plan
                .build_frame_with_overrides(
                    &scene,
                    &hierarchy,
                    &world,
                    &rotations,
                    &visual_overrides,
                )
                .map_err(invalid)?;
            Ok((world, rotations, plan, draw))
        };
        // The objects other games had a part in placing, by their new rows.
        let placed = || {
            // Without a plan nothing can be asked, and the error is its own.
            if draw_plan().is_err() {
                return Vec::new();
            }
            let row = |old: usize| remap.as_ref().map_or(Some(old), |remap| remap[old]);
            let moved = |mut placed: crate::net_reach::Placed| {
                placed.index = row(placed.index)?;
                Some(placed)
            };
            placed().into_iter().filter_map(moved).collect()
        };
        let below = || {
            Rc::new(crate::net_reach::Below::new(
                Arc::clone(&hierarchy),
                Arc::clone(&colliders),
                draw_plan().expect("made above"),
            ))
        };
        let ((world, rotations, draw_plan, draw), held) =
            crate::net_reach::resolve_settled(&mut local, placed, below, resolve)?;
        let held = held
            .into_iter()
            .map(|(index, place)| (scene.objects[index].id.clone(), place))
            .collect();
        Ok(Some(RebuiltPopulation {
            scene,
            hierarchy,
            object_indices,
            local: Arc::new(local),
            world,
            rotations,
            colliders,
            held,
            draw_plan,
            draw,
            lookup,
            visual_overrides: Arc::new(visual_overrides),
            remap,
            kinematic_owner: kinematic,
            spawned_animations,
            spawned_animator_states,
            spawned_scripts,
            components_changed,
        }))
    }
}

#[path = "component_population.rs"]
mod component_population;
use component_population::{sample_initial_animations, start_spawned_modules, SpawnedScripts};

#[path = "component_late_update.rs"]
mod component_late_update;
#[path = "component_lifecycle.rs"]
mod component_lifecycle;
#[path = "component_ui.rs"]
mod component_ui;

#[path = "component_animation_events.rs"]
mod component_animation_events;
#[path = "component_assets.rs"]
mod component_assets;
#[path = "component_beat.rs"]
mod component_beat;
#[path = "component_breaks.rs"]
mod component_breaks;
#[path = "component_commands.rs"]
pub(crate) mod component_commands;
#[path = "component_input_device.rs"]
pub(crate) mod component_input_device;
#[path = "component_net_messages.rs"]
mod component_net_messages;
#[path = "component_net_stand.rs"]
pub(crate) mod component_net_stand;
#[path = "component_object_loads.rs"]
mod component_object_loads;
#[path = "component_particle_hits.rs"]
mod component_particle_hits;
#[path = "component_parts.rs"]
mod component_parts;
pub use component_parts::WorldPartState;
#[path = "component_predict.rs"]
pub(crate) mod component_predict;
#[path = "component_read.rs"]
mod component_read;
pub(crate) use component_read::Reading;
#[path = "component_save_edits.rs"]
mod component_save_edits;
#[path = "component_tree_scripts.rs"]
mod component_tree_scripts;
use component_lifecycle::run_lifecycle_changes;

fn topology_diagnostic(authoring: &Authoring, binding_id: &str, reason: &str) -> Diagnostic {
    let error = diag(DiagnosticCode::InvalidOutput, Phase::Commit, reason);
    if let Some(binding) = authoring.bindings.get(binding_id) {
        error.context(
            binding_id,
            binding,
            authoring.sources.get(&binding.source_id),
        )
    } else {
        error
    }
}

fn prune_visual_overrides(overrides: &mut RuntimeVisualOverrides, lookup: &ObjectLookup) {
    overrides.lights.retain(|id, ov| {
        if !lookup.contains_light(id) {
            return false;
        }
        let (_, authored_intensity, authored_color, _) = lookup.authored_light(id);
        if ov.intensity == Some(authored_intensity) {
            ov.intensity = None;
        }
        if ov.color == Some(authored_color) {
            ov.color = None;
        }
        ov.intensity.is_some()
            || ov.color.is_some()
            || ov.enabled.is_some()
            || ov.shapes()
            || ov.affects_layers.is_some()
            || ov.light_shafts.is_some()
    });
    overrides.meshes.retain(|id, ov| {
        if !lookup.contains_mesh(id) {
            return false;
        }
        let (authored_tint, _) = lookup.authored_mesh(id);
        if ov.tint == Some(authored_tint) {
            ov.tint = None;
        }
        if ov.cast_shadows == Some(lookup.authored_cast_shadows(id)) {
            ov.cast_shadows = None;
        }
        if ov.material.as_deref() == lookup.authored_material(id) {
            ov.material = None;
        }
        if ov
            .material_values
            .as_ref()
            .is_some_and(|values| values.is_empty())
        {
            ov.material_values = None;
        }
        ov.tint.is_some()
            || ov.enabled.is_some()
            || ov.cast_shadows.is_some()
            || ov.material.is_some()
            || ov.material_values.is_some()
    });
    overrides.shapes.retain(|id, _| lookup.contains_mesh(id));
    if !overrides.flares.is_empty() {
        let flares: std::collections::HashSet<&str> = lookup
            .scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter(|part| matches!(part.kind, Component::LensFlare(_)))
            .map(|part| part.id.as_str())
            .collect();
        overrides
            .flares
            .retain(|id, _| flares.contains(id.as_str()));
    }
    if !overrides.lights_2d.is_empty() {
        let lights: std::collections::HashSet<&str> = lookup
            .scene
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter(|part| matches!(part.kind, Component::Light2d(_)))
            .map(|part| part.id.as_str())
            .collect();
        overrides
            .lights_2d
            .retain(|id, _| lights.contains(id.as_str()));
    }
    if overrides.ui.keys().any(|id| !lookup.contains_ui(id)) {
        Arc::make_mut(&mut overrides.ui).retain(|id, _| lookup.contains_ui(id));
    }
    overrides.object_enabled.clear();
    overrides
        .camera_fovs
        .retain(|id, _| lookup.contains_camera(id));
    overrides
        .camera_lenses
        .retain(|id, lens| lookup.contains_camera(id) && !lens.is_empty());
}

fn has_visual_writes(writes: &CallbackWrites) -> bool {
    !writes.lights.is_empty()
        || !writes.flares.is_empty()
        || !writes.lights_2d.is_empty()
        || !writes.meshes.is_empty()
        || !writes.shapes.is_empty()
        || !writes.ui.is_empty()
        || !writes.cameras.fovs.is_empty()
        || !writes.cameras.lenses.is_empty()
}

/// Whether a script's Game UI Follow differs between two override sets.
fn ui_follow_changed(
    next: &BTreeMap<String, rot_scene::game_ui::UiOverride>,
    before: &BTreeMap<String, rot_scene::game_ui::UiOverride>,
) -> bool {
    let follows = |map: &BTreeMap<String, rot_scene::game_ui::UiOverride>| {
        map.iter()
            .filter(|(_, entry)| entry.follow.is_some())
            .map(|(id, entry)| (id.clone(), entry.follow.clone()))
            .collect::<Vec<_>>()
    };
    (next.values().any(|entry| entry.follow.is_some())
        || before.values().any(|entry| entry.follow.is_some()))
        && follows(next) != follows(before)
}

/// The overrides after a tick's writes. Without a lookup (no scripts) the
/// writes come only from Timelines, which checked their components when
/// Play read them.
fn build_trial_overrides(
    base: &RuntimeVisualOverrides,
    writes: Option<&CallbackWrites>,
    lookup: Option<&ObjectLookup>,
) -> (RuntimeVisualOverrides, bool) {
    let contains = |check: fn(&ObjectLookup, &str) -> bool, id: &str| {
        lookup.is_none_or(|lookup| check(lookup, id))
    };
    let mut next = base.clone();
    let mut visual_changed = false;
    if let Some(writes) = writes {
        for (id, ov) in &writes.lights {
            if !contains(ObjectLookup::contains_light, id) {
                continue;
            }
            if ov.draws() {
                let entry = next.lights.entry(id.clone()).or_default();
                if let Some(v) = ov.intensity {
                    entry.intensity = Some(v);
                    visual_changed = true;
                }
                if let Some(c) = ov.color {
                    entry.color = Some(c);
                    visual_changed = true;
                }
                if let Some(range) = ov.range {
                    entry.range = Some(range);
                    visual_changed = true;
                }
                if let Some(angle) = ov.spot_angle {
                    entry.spot_angle = Some(angle);
                    visual_changed = true;
                }
                if let Some(layers) = ov.affects_layers {
                    entry.affects_layers = Some(layers);
                    visual_changed = true;
                }
                if let Some(on) = ov.light_shafts {
                    entry.light_shafts = Some(on);
                    visual_changed = true;
                }
                for (set, slot) in [
                    (ov.width, &mut entry.width),
                    (ov.height, &mut entry.height),
                    (ov.radius, &mut entry.radius),
                ] {
                    if set.is_some() {
                        *slot = set;
                        visual_changed = true;
                    }
                }
            }
        }
        for (id, set) in &writes.lights_2d {
            let entry = next.lights_2d.entry(id.clone()).or_default();
            entry.enabled = set.enabled.or(entry.enabled);
            entry.intensity = set.intensity.or(entry.intensity);
            entry.color = set.color.or(entry.color);
            entry.outer_radius = set.outer_radius.or(entry.outer_radius);
            visual_changed = true;
        }
        for (id, set) in &writes.flares {
            let entry = next.flares.entry(id.clone()).or_default();
            entry.enabled = set.enabled.or(entry.enabled);
            entry.intensity = set.intensity.or(entry.intensity);
            visual_changed = true;
        }
        for (id, ov) in &writes.meshes {
            if !contains(ObjectLookup::contains_mesh, id) {
                continue;
            }
            if let Some(tint) = ov.tint {
                next.meshes.entry(id.clone()).or_default().tint = Some(tint);
                visual_changed = true;
            }
            if let Some(mode) = ov.cast_shadows {
                next.meshes.entry(id.clone()).or_default().cast_shadows = Some(mode);
                visual_changed = true;
            }
            if let Some(material) = &ov.material {
                let entry = next.meshes.entry(id.clone()).or_default();
                entry.material = lookup
                    .is_none_or(|lookup| lookup.authored_material(id) != Some(material.as_str()))
                    .then(|| material.clone());
                visual_changed = true;
            }
            if let Some(values) = &ov.material_values {
                let entry = next.meshes.entry(id.clone()).or_default();
                entry.material_values = (!values.is_empty()).then(|| Arc::clone(values));
                visual_changed = true;
            }
        }
        if let Some(lookup) = lookup.filter(|_| !writes.shapes.is_empty()) {
            writes.shapes.write_over(&mut next.shapes, &lookup.scene);
            visual_changed = true;
        }
        for (id, changes) in &writes.ui {
            if !contains(ObjectLookup::contains_ui, id) {
                continue;
            }
            let entry = Arc::make_mut(&mut next.ui).entry(id.clone()).or_default();
            let previous = entry.clone();
            // A script's text and a keyed string's values replace each other.
            if changes.text.is_some() {
                entry.text.clone_from(&changes.text);
                entry.values = None;
            }
            if changes.input_text_change.is_some() {
                entry.input_text_change = changes.input_text_change;
            }
            if changes.values.is_some() {
                entry.values.clone_from(&changes.values);
                entry.text = None;
            }
            if changes.color.is_some() {
                entry.color = changes.color;
            }
            if changes.value.is_some() {
                entry.value = changes.value;
            }
            if changes.fill.is_some() {
                entry.fill = changes.fill;
            }
            if changes.interactable.is_some() {
                entry.interactable = changes.interactable;
            }
            if changes.position.is_some() {
                entry.position = changes.position;
            }
            if changes.options.is_some() {
                entry.options.clone_from(&changes.options);
            }
            if changes.anchored.is_some() {
                entry.anchored = changes.anchored;
            }
            if changes.size.is_some() {
                entry.size = changes.size;
            }
            if changes.opacity.is_some() {
                entry.opacity = changes.opacity;
            }
            if changes.rich_text.is_some() {
                entry.rich_text = changes.rich_text;
            }
            if changes.clip_children.is_some() {
                entry.clip_children = changes.clip_children;
            }
            if changes.follow.is_some() {
                entry.follow.clone_from(&changes.follow);
            }
            if let Some(tweens) = changes.tweens {
                entry.tweens = (tweens.running() > 0).then_some(tweens);
            }
            visual_changed |= previous != *entry;
        }
        if !writes.cameras.fovs.is_empty() {
            next.camera_fovs.extend(writes.cameras.fovs.clone());
            visual_changed = true;
        }
        if !writes.cameras.lenses.is_empty() {
            super::runtime_camera::merge_lenses(&mut next.camera_lenses, &writes.cameras.lenses);
            visual_changed = true;
        }
    }
    if let Some(lookup) = lookup {
        prune_visual_overrides(&mut next, lookup);
    }
    (next, visual_changed)
}

fn stage_layer_overrides(
    scene: &ComponentScene,
    committed: Option<&Arc<LayerOverrides>>,
    writes: Option<&CallbackWrites>,
) -> Option<Arc<LayerOverrides>> {
    let writes = &writes?.object_layers;
    if writes.is_empty() {
        return None;
    }
    let mut layers = committed.cloned().unwrap_or_default();
    Arc::make_mut(&mut layers).extend(
        writes
            .iter()
            .map(|(&index, &assignment)| (scene.objects[index].id.clone(), assignment)),
    );
    Some(layers)
}

/// Animators enabled in `next` that were authored off in `previous` and do
/// not run: (owner index in `next`, component ID).
fn switched_on_animators(
    previous: &ComponentScene,
    next: &ComponentScene,
    running: &[ResolvedComponentAnimation],
) -> Vec<(usize, String)> {
    let was_off: HashSet<&str> = previous
        .objects
        .iter()
        .flat_map(|object| &object.components)
        .filter(|component| {
            !component.enabled && matches!(component.kind, Component::Animator { .. })
        })
        .map(|component| component.id.as_str())
        .collect();
    if was_off.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for (owner, object) in next.objects.iter().enumerate() {
        for component in &object.components {
            if component.enabled
                && was_off.contains(component.id.as_str())
                && !running
                    .iter()
                    .any(|animation| animation.component_id == component.id)
            {
                found.push((owner, component.id.clone()));
            }
        }
    }
    found
}

/// No `play_from_pose` calls this tick.
static EMPTY_FROM_POSE: BTreeMap<String, FromPoseRequest> = BTreeMap::new();

fn scene_with_write_toggles(
    base_scene: &ComponentScene,
    writes: Option<&CallbackWrites>,
) -> Option<ComponentScene> {
    let writes = writes?;
    let has_light_en = writes.lights.values().any(|o| o.enabled.is_some());
    let has_mesh_en = writes.meshes.values().any(|o| o.enabled.is_some());
    let has_scene_edits = !writes.object_enabled.is_empty()
        || has_light_en
        || has_mesh_en
        || !writes.cameras.enabled.is_empty()
        || !writes.cameras.priorities.is_empty()
        || !writes.body_types.is_empty()
        || !writes.animators_enabled.is_empty()
        || !writes.tiles.is_empty();
    if !has_scene_edits {
        return None;
    }
    let mut scene = base_scene.clone();
    for (index, &enabled) in &writes.object_enabled {
        if let Some(obj) = scene.objects.get_mut(*index) {
            obj.enabled = enabled;
        }
    }
    for obj in &mut scene.objects {
        for comp in &mut obj.components {
            match &mut comp.kind {
                Component::Light { .. } => {
                    if let Some(Some(enabled)) = writes.lights.get(&comp.id).map(|o| o.enabled) {
                        comp.enabled = enabled;
                    }
                }
                Component::MeshRenderer { .. } => {
                    if let Some(Some(enabled)) = writes.meshes.get(&comp.id).map(|o| o.enabled) {
                        comp.enabled = enabled;
                    }
                }
                Component::Camera { priority, .. } => {
                    writes.cameras.apply(&comp.id, priority, &mut comp.enabled);
                }
                Component::RigidBody { body_type, .. } => {
                    if let Some(next) = writes.body_types.get(&comp.id) {
                        *body_type = *next;
                    }
                }
                Component::Animator { .. } => {
                    if let Some(&enabled) = writes.animators_enabled.get(&comp.id) {
                        comp.enabled = enabled;
                    }
                }
                // Checked when staged; the whole tick's cells land at once.
                Component::Tilemap(tilemap) => {
                    if let Some(edits) = writes.tiles.get(&comp.id) {
                        for layer in 0..tilemap.layers.len() {
                            let mut edits = edits
                                .iter()
                                .filter(|edit| edit.0 == layer)
                                .map(|&(_, x, y, tile)| (x, y, tile))
                                .peekable();
                            if edits.peek().is_none() {
                                continue;
                            }
                            if let Ok(cells) = tilemap.painted(layer, edits) {
                                tilemap.layers[layer].cells = cells;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Some(scene)
}

fn diag(code: DiagnosticCode, phase: Phase, message: &str) -> Diagnostic {
    Diagnostic::plain(code, phase, message)
}

fn invalid_commit(error: rot_scene::SceneError) -> Diagnostic {
    diag(
        DiagnosticCode::InvalidOutput,
        Phase::Commit,
        &error.to_string(),
    )
}

fn stage_transform_write(
    committed: &[Transform],
    staged: &mut Option<Vec<Transform>>,
    owner_idx: usize,
    pose: Transform,
) {
    let current = staged.as_deref().unwrap_or(committed);
    if !same_transform(&current[owner_idx], &pose) {
        staged.get_or_insert_with(|| committed.to_vec())[owner_idx] = pose;
    }
}

#[cfg(test)]
impl Runtime {
    /// Whether this session's `on_update` callbacks run in one Lua batch.
    pub(crate) fn runs_script_batch(&self) -> bool {
        self.component_world
            .as_ref()
            .and_then(|world| world.modules.as_ref())
            .is_some_and(|modules| modules.borrow().batch.is_some())
    }

    /// The properties table of a running script, for tests that carry a
    /// Lua value from one Play session into the next.
    pub(crate) fn script_properties(&self, component_id: &str) -> Option<mlua::Table> {
        let world = self.component_world.as_ref()?;
        let index = world
            .scripts
            .iter()
            .position(|slot| slot.component_id == component_id)?;
        let modules = world.modules.as_ref()?.borrow();
        Some(modules.instances[index].as_ref()?.props.clone())
    }
}

/// The call targets of the running scripts, taken before a pass that may
/// run Lua outside each script's own callback.
fn script_calls(runtime: &Runtime) -> Option<Rc<ScriptCalls>> {
    let modules = runtime.component_world.as_ref()?.modules.as_ref()?;
    Some(Rc::clone(&modules.borrow().calls))
}

/// After such a pass, a failure marks every event listener and callee that
/// ran, as their Lua state moved on while the world rolled back. The next
/// step is then refused until they are replaced or Play restarts.
fn settle_calls(runtime: &Runtime, calls: Option<Rc<ScriptCalls>>, failed: bool) {
    let Some(calls) = calls else {
        return;
    };
    let ran = calls.take_ran();
    if !failed || ran.is_empty() {
        return;
    }
    let Some(modules) = runtime
        .component_world
        .as_ref()
        .and_then(|world| world.modules.as_ref())
    else {
        return;
    };
    let mut modules = modules.borrow_mut();
    if Rc::ptr_eq(&modules.calls, &calls) {
        modules.mark_ran(&ran, runtime.tick.saturating_add(1));
    }
}

fn mark_batch_slots_attempted(
    modules: &mut Option<std::cell::RefMut<'_, lua_component::Modules>>,
    upto: usize,
    extra_slot: Option<usize>,
    attempted_tick: u64,
) {
    let Some(mods) = modules.as_deref_mut() else {
        return;
    };
    mods.max_attempt = mods.max_attempt.max(attempted_tick);
    let slots: Vec<usize> = mods
        .batch
        .as_ref()
        .map(|b| b.slot_index_vec[..upto.min(b.slot_index_vec.len())].to_vec())
        .unwrap_or_default();
    for slot_idx in slots {
        if let Some(module) = mods.instances[slot_idx].as_mut() {
            module.last_attempt = attempted_tick;
        }
    }
    if let Some(slot_idx) = extra_slot {
        if let Some(Some(module)) = mods.instances.get_mut(slot_idx) {
            module.last_attempt = attempted_tick;
        }
    }
}

pub(crate) fn validate_component_colliders(
    scene: &ComponentScene,
    colliders: &[ComponentColliderSlot],
    local: &[Transform],
    world: &[DMat4],
    rotations: &[DQuat],
    parents: &[Option<usize>],
    phase: Phase,
) -> Result<(), Diagnostic> {
    for slot in colliders {
        if matches!(slot.collider.shape, rot_scene::ColliderShape::Mesh { .. }) {
            continue;
        }
        let transform = world_collider_transform(
            &local[slot.owner_index],
            world[slot.owner_index],
            rotations[slot.owner_index],
            parents[slot.owner_index].is_some(),
        )
        .map_err(|error| {
            diag(
                DiagnosticCode::InvalidOutput,
                phase,
                &format!(
                    "{} world transform: {error}",
                    scene.objects[slot.owner_index].id
                ),
            )
        })?;
        slot.collider.resolve(&transform).map_err(|error| {
            diag(
                DiagnosticCode::InvalidOutput,
                phase,
                &format!("{} collider: {error}", scene.objects[slot.owner_index].id),
            )
        })?;
    }
    Ok(())
}

/// Live scene display/post/atmosphere settings applied without restarting Play.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveDisplayPatch {
    pub display: DisplayProfile,
    pub background: Option<BackgroundColor>,
    pub sky: Option<Sky>,
    pub sky_image: Option<rot_scene::SkyImage>,
    pub fog: Option<Fog>,
    pub post_process: Option<PostProcess>,
    pub screen_color: Option<std::sync::Arc<str>>,
    pub ambient: Option<Ambient>,
}

/// Non-structural scene edits applied transactionally to a running or paused Play session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveComponentPatch {
    pub transforms: BTreeMap<String, Transform>,
    pub object_enabled: BTreeMap<String, bool>,
    pub object_names: BTreeMap<String, String>,
    pub object_tags: BTreeMap<String, Vec<String>>,
    pub object_layers: BTreeMap<String, LayerAssignment>,
    pub components: Vec<(String, ComponentInstance)>,
    pub animator_params: Vec<LiveAnimatorParamPatch>,
    pub audio_values: Vec<rot_scene::component_audio::AudioCommand>,
    pub materials: BTreeMap<String, Option<OpaqueMaterial>>,
    pub display: Option<LiveDisplayPatch>,
    pub gameplay_camera: Option<Option<String>>,
    pub gravity: Option<Option<[f32; 3]>>,
    /// Changed Physics Material files by asset ID. Every Collider that
    /// names one takes the new values and rules at once.
    pub physics_materials: BTreeMap<String, rot_scene::physics_material::PhysicsMaterial>,
}

impl LiveComponentPatch {
    pub fn is_empty(&self) -> bool {
        self.transforms.is_empty()
            && self.object_enabled.is_empty()
            && self.object_names.is_empty()
            && self.object_tags.is_empty()
            && self.object_layers.is_empty()
            && self.components.is_empty()
            && self.animator_params.is_empty()
            && self.audio_values.is_empty()
            && self.materials.is_empty()
            && self.display.is_none()
            && self.gameplay_camera.is_none()
            && self.gravity.is_none()
            && self.physics_materials.is_empty()
    }

    pub fn merge(&mut self, newer: Self) {
        self.transforms.extend(newer.transforms);
        self.object_enabled.extend(newer.object_enabled);
        self.object_names.extend(newer.object_names);
        self.object_tags.extend(newer.object_tags);
        self.object_layers.extend(newer.object_layers);
        for (object_id, component) in newer.components {
            if let Some((_, existing)) = self
                .components
                .iter_mut()
                .find(|(oid, existing)| oid == &object_id && existing.id == component.id)
            {
                *existing = component;
            } else {
                self.components.push((object_id, component));
            }
        }
        self.animator_params.extend(newer.animator_params);
        self.audio_values.extend(newer.audio_values);
        self.materials.extend(newer.materials);
        if let Some(display) = newer.display {
            self.display = Some(display);
        }
        if let Some(gameplay_camera) = newer.gameplay_camera {
            self.gameplay_camera = Some(gameplay_camera);
        }
        if let Some(gravity) = newer.gravity {
            self.gravity = Some(gravity);
        }
        self.physics_materials.extend(newer.physics_materials);
    }

    /// Computes a live-applicable patch between two scenes, returning `None` if a
    /// structural change requires restarting Play.
    pub fn from_scene_diff(before: &ComponentScene, after: &ComponentScene) -> Option<Self> {
        if before.id != after.id
            || before.actions != after.actions
            || before.hud != after.hud
            || before.sources != after.sources
            || before.script_files != after.script_files
            || before.script_modules != after.script_modules
            || before.animation_clips != after.animation_clips
            || before.timeline_sequences != after.timeline_sequences
            || before.runtime_prefabs != after.runtime_prefabs
            || before.objects.len() != after.objects.len()
        {
            return None;
        }
        if before
            .physics_materials
            .keys()
            .any(|id| !after.physics_materials.contains_key(id))
        {
            return None;
        }
        let mut patch = Self::default();
        for (id, material) in &after.physics_materials {
            if before.physics_materials.get(id) != Some(material) {
                patch.physics_materials.insert(id.clone(), *material);
            }
        }
        for (id, material) in &after.materials {
            if before.materials.get(id) != Some(material) {
                patch.materials.insert(id.clone(), Some(material.clone()));
            }
        }
        for id in before.materials.keys() {
            if !after.materials.contains_key(id) {
                patch.materials.insert(id.clone(), None);
            }
        }
        if before.display != after.display
            || before.background != after.background
            || before.sky != after.sky
            || before.sky_image != after.sky_image
            || before.fog != after.fog
            || before.post_process != after.post_process
            || before.screen_color != after.screen_color
            || before.ambient != after.ambient
        {
            patch.display = Some(LiveDisplayPatch {
                display: after.display,
                background: after.background,
                sky: after.sky,
                sky_image: after.sky_image.clone(),
                fog: after.fog,
                post_process: after.post_process.clone(),
                screen_color: after.screen_color.clone(),
                ambient: after.ambient.clone(),
            });
        }
        if before.gameplay_camera != after.gameplay_camera {
            patch.gameplay_camera = Some(after.gameplay_camera.clone());
        }
        if before.gravity != after.gravity {
            patch.gravity = Some(after.gravity);
        }
        for (prev, next) in before.objects.iter().zip(after.objects.iter()) {
            if prev.id != next.id
                || prev.parent != next.parent
                || prev.components.len() != next.components.len()
            {
                return None;
            }
            if prev.transform != next.transform {
                patch
                    .transforms
                    .insert(next.id.clone(), next.transform.clone());
            }
            if prev.enabled != next.enabled {
                patch.object_enabled.insert(next.id.clone(), next.enabled);
            }
            if prev.name != next.name {
                patch
                    .object_names
                    .insert(next.id.clone(), next.name.clone());
            }
            if prev.layer_assignment() != next.layer_assignment() {
                patch
                    .object_layers
                    .insert(next.id.clone(), next.layer_assignment());
            }
            if prev.tags != next.tags {
                patch.object_tags.insert(next.id.clone(), next.tags.clone());
            }
            for (c_prev, c_next) in prev.components.iter().zip(next.components.iter()) {
                if c_prev.id != c_next.id
                    || std::mem::discriminant(&c_prev.kind) != std::mem::discriminant(&c_next.kind)
                {
                    return None;
                }
                match (&c_prev.kind, &c_next.kind) {
                    (Component::AudioSource(before), Component::AudioSource(after))
                        if before.clip != after.clip =>
                    {
                        // A run only owns the WAV assets captured at Reset.
                        return None;
                    }
                    (Component::WorldPart(before), Component::WorldPart(after))
                        if before.scene != after.scene =>
                    {
                        // Play holds the scenes baked when it started.
                        return None;
                    }
                    (
                        Component::Script {
                            binding: b_prev,
                            source_kind: sk_prev,
                            movement: mv_prev,
                        },
                        Component::Script {
                            binding: b_next,
                            source_kind: sk_next,
                            movement: mv_next,
                        },
                    ) => {
                        if c_prev.enabled != c_next.enabled
                            || b_prev.enabled != b_next.enabled
                            || b_prev.source_id != b_next.source_id
                            || b_prev.target != b_next.target
                            || b_prev.state_defaults != b_next.state_defaults
                            || b_prev.commands != b_next.commands
                            || sk_prev != sk_next
                            || mv_prev != mv_next
                            || sound_assets_differ(&b_prev.properties, &b_next.properties)
                        {
                            return None;
                        }
                        if b_next.properties.iter().any(|(name, value)| {
                            matches!(
                                value,
                                PropertyValue::PrefabRef(Some(_))
                                    | PropertyValue::SceneRef(Some(_))
                                    | PropertyValue::SoundRef(_)
                                    | PropertyValue::PrefabList(_)
                                    | PropertyValue::SceneList(_)
                            ) && b_prev.properties.get(name) != Some(value)
                        }) {
                            return None;
                        }
                        if b_prev.properties != b_next.properties {
                            patch.components.push((next.id.clone(), c_next.clone()));
                        }
                    }
                    (
                        Component::Animator {
                            binding: a_prev,
                            start_playback: s_prev,
                            playback_speed: sp_prev,
                            state_machine: sm_prev,
                            root_motion: rm_prev,
                        },
                        Component::Animator {
                            binding: a_next,
                            start_playback: s_next,
                            playback_speed: sp_next,
                            state_machine: sm_next,
                            root_motion: rm_next,
                        },
                    ) => {
                        if c_prev.enabled != c_next.enabled
                            || a_prev.clip != a_next.clip
                            || s_prev != s_next
                            || sm_prev != sm_next
                            || rm_prev != rm_next
                        {
                            return None;
                        }
                        if a_prev.looping != a_next.looping || sp_prev != sp_next {
                            patch.components.push((next.id.clone(), c_next.clone()));
                        }
                    }
                    _ => {
                        if c_prev != c_next {
                            patch.components.push((next.id.clone(), c_next.clone()));
                        }
                    }
                }
            }
        }
        Some(patch)
    }
}

fn sound_assets(props: &BTreeMap<String, PropertyValue>) -> Vec<(&str, Option<&str>)> {
    props
        .iter()
        .filter_map(|(k, v)| match v {
            PropertyValue::SoundRef(sound) => Some((k.as_str(), sound.asset_id.as_deref())),
            _ => None,
        })
        .collect()
}

fn sound_assets_differ(
    before: &BTreeMap<String, PropertyValue>,
    after: &BTreeMap<String, PropertyValue>,
) -> bool {
    sound_assets(before) != sound_assets(after)
}

impl Runtime {
    fn publish_physics_debug(
        &mut self,
        sweeps: Vec<super::physics_debug::Contact>,
        truncated: bool,
    ) {
        let mut snapshot = super::physics_debug::Snapshot {
            tick: self.tick,
            commit_revision: self.commit_revision,
            epoch: self.physics_debug_epoch,
            sweeps,
            truncated,
            ..Default::default()
        };
        if let Some(world) = &self.component_world {
            if let Some(physics) = &world.physics {
                physics.borrow().debug_snapshot(
                    &world.scene,
                    CollisionLayers {
                        settings: self.physics_settings(),
                        overrides: world.layer_overrides.as_deref(),
                    },
                    &mut snapshot,
                );
                snapshot.truncated |= physics.borrow().debug_force_volumes(
                    &world.scene,
                    &world.hierarchy,
                    &world.world_matrices,
                    &world.world_rotations,
                    &mut snapshot,
                );
            } else {
                snapshot.sweeps.clear();
            }
            let (walkable, cut) = world
                .nav
                .outline(super::physics_debug::Snapshot::WALKABLE_LIMIT);
            snapshot.walkable = walkable;
            snapshot.truncated |= cut;
            let cut = world.nav.debug(
                &world.scene,
                &world.nav_agents,
                &world.world_matrices,
                &mut snapshot,
            );
            snapshot.truncated |= cut;
        }
        self.physics_debug = Some(Arc::new(snapshot));
    }

    pub fn physics_settings(&self) -> &PhysicsSettings {
        self.scene_flow.physics_settings()
    }

    /// Replace project collision settings in place, retaining the current Play state.
    pub fn set_physics_settings(&mut self, settings: PhysicsSettings) -> bool {
        self.physics_debug = None;
        if self.physics_settings() == &settings {
            return false;
        }
        if let Some(world) = &mut self.component_world {
            if let Some(physics) = &world.physics {
                physics.borrow_mut().sync_collision_layers(
                    &world.scene,
                    CollisionLayers {
                        settings: &settings,
                        overrides: world.layer_overrides.as_deref(),
                    },
                );
            }
            let scene = Arc::clone(&world.scene);
            if world
                .sprites
                .set_layers(settings.sorting_layers(), &scene, &world.hierarchy)
            {
                let table = world
                    .sprites
                    .current()
                    .or_else(|| world.draw_plan.sprites().cloned());
                self.draw_frame.set_sprites(table);
            }
        }
        self.scene_flow.set_physics_settings(settings);
        true
    }
}

impl Engine {
    /// Apply live transform, component, material, and display edits to a running
    /// or paused Play session without resetting scripts, tick, or local state.
    pub fn apply_live_patch(
        &mut self,
        runtime: &mut Runtime,
        patch: &LiveComponentPatch,
    ) -> Result<bool, Diagnostic> {
        if patch.is_empty() {
            return Ok(false);
        }
        let camera_presentation = CameraPresentation::stage(&runtime.draw_frame, None, false);
        let previous_chase = runtime.draw_frame.chase_camera_samples().cloned();
        let Some(world) = &runtime.component_world else {
            return Ok(false);
        };
        let module_set = world.modules.clone();
        let modules = module_set.as_ref().map(|modules| modules.borrow_mut());
        if let Some(modules) = &modules {
            modules.validate(self, runtime.tick)?;
            if modules.max_attempt > runtime.tick {
                let index = modules
                    .instances
                    .iter()
                    .position(|opt| {
                        opt.as_ref()
                            .is_some_and(|module| module.last_attempt > runtime.tick)
                    })
                    .unwrap_or(0);
                let slot = &world.scripts[index];
                let binding = &runtime.authoring.bindings[&slot.component_id];
                return Err(diag(
                    DiagnosticCode::Runtime,
                    Phase::Setup,
                    "A previous tick was discarded after Lua ran. Restart Play or replace the affected script before continuing.",
                )
                .context(
                    &slot.component_id,
                    binding,
                    runtime.authoring.sources.get(&binding.source_id),
                ));
            }
        }

        use rot_scene::component_audio::SourceAction;
        for change in &patch.audio_values {
            let valid = match change.action {
                SourceAction::SetVolume(value) => (0.0..=1.0).contains(&value),
                SourceAction::SetPitch(value) => (0.1..=3.0).contains(&value),
                SourceAction::SetLooping(_) => true,
                _ => false,
            };
            if !valid {
                return Err(invalid_commit(rot_scene::SceneError::Invalid(
                    "Invalid live Audio Source value.".into(),
                )));
            }
        }

        let mut staged_local: Option<Vec<Transform>> = None;
        let mut transformed_owners: Vec<usize> = Vec::new();
        for (object_id, pose) in &patch.transforms {
            let Some(&index) = world.object_indices.get(object_id) else {
                continue;
            };
            pose.validate().map_err(|error| {
                diag(
                    DiagnosticCode::InvalidOutput,
                    Phase::Commit,
                    &format!("invalid live transform on {object_id}: {error}"),
                )
            })?;
            let current = staged_local.as_deref().unwrap_or(&world.local_transforms);
            if !same_transform(&current[index], pose) {
                let target = staged_local
                    .get_or_insert_with(|| world.spare_local.clone_from(&world.local_transforms));
                target[index] = pose.clone();
                transformed_owners.push(index);
            }
        }

        if !transformed_owners.is_empty() && world.hierarchy.parents.iter().any(Option::is_some) {
            let mut dirty = vec![false; world.hierarchy.order.len()];
            for &owner in &transformed_owners {
                dirty[owner] = true;
            }
            transformed_owners.clear();
            for &owner in &world.hierarchy.order {
                if dirty[owner]
                    || world.hierarchy.parents[owner].is_some_and(|parent| dirty[parent])
                {
                    dirty[owner] = true;
                    transformed_owners.push(owner);
                }
            }
        }

        let needs_scene = !patch.object_enabled.is_empty()
            || !patch.object_names.is_empty()
            || !patch.object_tags.is_empty()
            || !patch.object_layers.is_empty()
            || !patch.components.is_empty()
            || !patch.materials.is_empty()
            || patch.display.is_some()
            || patch.gameplay_camera.is_some()
            || patch.gravity.is_some()
            || !patch.physics_materials.is_empty();

        struct ScriptPropUpdate {
            component_id: String,
            slot_index: Option<usize>,
            properties: BTreeMap<String, PropertyValue>,
            table: Option<mlua::Table>,
        }

        let mut staged_scene: Option<ComponentScene> = None;
        let mut staged_hierarchy: Option<Arc<ObjectHierarchy>> = None;
        let mut staged_colliders: Option<Vec<ComponentColliderSlot>> = None;
        let mut staged_draw_plan: Option<Arc<ComponentDrawPlan>> = None;
        let mut staged_overrides: Option<RuntimeVisualOverrides> = None;
        let mut layers = world.layer_overrides.clone();
        if let Some(overrides) = &mut layers {
            if !patch.object_layers.is_empty() {
                Arc::make_mut(overrides).retain(|id, _| !patch.object_layers.contains_key(id));
            }
        }
        let mut physics_dirty = false;
        let mut collider_materials = Vec::new();
        let mut script_prop_updates: Vec<ScriptPropUpdate> = Vec::new();
        let mut animator_updates: Vec<(String, bool, f64)> = Vec::new();
        let mut group_edits: Vec<(String, Vec<rot_scene::target_group::GroupMember>)> = Vec::new();
        let mut staged_animator_states: Option<Vec<RuntimeAnimatorState>> = None;
        let mut staged_animations: Option<Vec<ResolvedComponentAnimation>> = None;

        if needs_scene {
            let mut next_scene = (*world.scene).clone();
            let mut next_overrides = (*world.visual_overrides).clone();
            let mut overrides_changed = false;
            let mut colliders_dirty = false;
            let path_meshes = world
                .scene
                .objects
                .iter()
                .any(|object| rot_scene::path_mesh::of(&object.components).is_some());

            for (object_id, &enabled) in &patch.object_enabled {
                let Some(&index) = world.object_indices.get(object_id) else {
                    continue;
                };
                // A hidden object takes it when the session shows it again.
                if world.net_sync.hidden_enabled(object_id).is_some() {
                    continue;
                }
                if next_scene.objects[index].enabled != enabled {
                    next_scene.objects[index].enabled = enabled;
                    colliders_dirty = true;
                    physics_dirty = true;
                }
                if next_overrides.object_enabled.remove(&index).is_some() {
                    overrides_changed = true;
                }
            }
            for (object_id, name) in &patch.object_names {
                if let Some(&index) = world.object_indices.get(object_id) {
                    next_scene.objects[index].name.clone_from(name);
                }
            }
            for (id, &assignment) in &patch.object_layers {
                if let Some(&index) = world.object_indices.get(id) {
                    assignment.validate().map_err(|error| {
                        diag(DiagnosticCode::InvalidOutput, Phase::Commit, &error)
                    })?;
                    next_scene.objects[index].set_layer_assignment(assignment);
                }
            }
            for (id, tags) in &patch.object_tags {
                if let Some(&index) = world.object_indices.get(id) {
                    next_scene.objects[index].tags.clone_from(tags);
                }
            }
            for (id, material) in &patch.materials {
                if let Some(material) = material {
                    next_scene.materials.insert(id.clone(), material.clone());
                } else {
                    next_scene.materials.remove(id);
                }
            }
            if let Some(display) = &patch.display {
                next_scene.display = display.display;
                next_scene.background = display.background;
                next_scene.sky = display.sky;
                next_scene.sky_image.clone_from(&display.sky_image);
                next_scene.fog = display.fog;
                next_scene.post_process.clone_from(&display.post_process);
                next_scene.screen_color = display.screen_color.clone();
                next_scene.ambient.clone_from(&display.ambient);
            }
            if let Some(gameplay_camera) = &patch.gameplay_camera {
                next_scene.gameplay_camera.clone_from(gameplay_camera);
            }
            if let Some(gravity) = &patch.gravity {
                next_scene.gravity = *gravity;
                physics_dirty = true;
            }
            for (id, material) in &patch.physics_materials {
                next_scene.physics_materials.insert(id.clone(), *material);
            }

            for (object_id, updated) in &patch.components {
                let Some(&index) = world.object_indices.get(object_id) else {
                    continue;
                };
                let Some(existing) = next_scene.objects[index]
                    .components
                    .iter_mut()
                    .find(|comp| comp.id == updated.id)
                else {
                    // A script removed it: the authored edit has nothing to
                    // change until Play starts again.
                    if modules.as_ref().is_some_and(|modules| {
                        let session = &modules.lookup.session;
                        session.is_authored(object_id, &updated.id)
                    }) {
                        continue;
                    }
                    return Err(diag(
                        DiagnosticCode::InvalidAuthoring,
                        Phase::Commit,
                        &format!("unknown component {} on {object_id}", updated.id),
                    ));
                };
                if std::mem::discriminant(&existing.kind) != std::mem::discriminant(&updated.kind) {
                    return Err(diag(
                        DiagnosticCode::InvalidAuthoring,
                        Phase::Commit,
                        &format!("component kind mismatch for {} on {object_id}", updated.id),
                    ));
                }
                match &updated.kind {
                    Component::Collider {
                        role,
                        offset,
                        shape,
                        friction,
                        bounciness,
                        one_way,
                        material,
                    } => {
                        colliders_dirty = true;
                        let surface = rot_scene::physics_material::collider_surface(
                            *friction,
                            *bounciness,
                            material.as_deref(),
                            &next_scene.physics_materials,
                        );
                        if let (true, Ok(surface)) = (
                            existing.enabled == updated.enabled
                                && matches!(&existing.kind, Component::Collider {
                                    role: previous_role, offset: previous_offset,
                                    shape: previous_shape, one_way: previous_one_way, ..
                                } if (previous_role, previous_offset, previous_shape, previous_one_way)
                                    == (role, offset, shape, one_way)),
                            surface,
                        ) {
                            collider_materials.push((updated.id.clone(), surface));
                        } else {
                            physics_dirty = true;
                        }
                    }
                    Component::RigidBody { .. }
                    | Component::Joint { .. }
                    | Component::Breakable(_)
                    | Component::CharacterController { .. }
                    | Component::Vehicle(_) => {
                        physics_dirty = true;
                    }
                    Component::Light { .. } => {
                        if next_overrides.lights.remove(&updated.id).is_some() {
                            overrides_changed = true;
                        }
                    }
                    Component::Foliage(_) | Component::UiOnScreenControl(_) => {}
                    Component::Tilemap(tilemap) => {
                        if crate::spatial::tilemap_colliders_changed(existing, updated, tilemap) {
                            colliders_dirty = true;
                            physics_dirty = true;
                        }
                    }
                    Component::MeshRenderer {
                        geometry, shapes, ..
                    } => {
                        if let (Some(held), Component::MeshRenderer { shapes: before, .. }) =
                            (next_overrides.shapes.get_mut(&updated.id), &existing.kind)
                        {
                            animator::shapes::follow_edit(Arc::make_mut(held), before, shapes);
                        }
                        if matches!(&existing.kind, Component::MeshRenderer { geometry: previous, .. } if previous != geometry)
                            && world.colliders.iter().any(|slot| {
                                slot.owner_index == index
                                    && matches!(
                                        slot.collider.shape,
                                        rot_scene::ColliderShape::Mesh { .. }
                                    )
                            })
                        {
                            physics_dirty = true;
                        }
                        if next_overrides.meshes.remove(&updated.id).is_some() {
                            overrides_changed = true;
                        }
                    }
                    Component::Camera { .. } => {
                        if next_overrides.camera_fovs.remove(&updated.id).is_some() {
                            overrides_changed = true;
                        }
                        if next_overrides.camera_lenses.remove(&updated.id).is_some() {
                            overrides_changed = true;
                        }
                    }
                    Component::Animator {
                        binding,
                        playback_speed,
                        ..
                    } => {
                        animator_updates.push((
                            updated.id.clone(),
                            binding.looping,
                            f64::from(*playback_speed),
                        ));
                    }
                    Component::Script { binding, .. } => {
                        for value in binding.properties.values() {
                            value.validate().map_err(|error| {
                                diag(
                                    DiagnosticCode::InvalidAuthoring,
                                    Phase::Commit,
                                    &error.to_string(),
                                )
                            })?;
                        }
                        let slot_index = world
                            .scripts
                            .iter()
                            .position(|slot| slot.component_id == updated.id);
                        let table = if let (Some(slot_idx), Some(mods)) = (slot_index, &modules) {
                            mods.instances[slot_idx]
                                .as_ref()
                                .map(|module| {
                                    lua_component::build_props_table(
                                        &self.lua,
                                        &self.component_cache,
                                        &binding.properties,
                                        module.defaults.as_ref(),
                                        &mods.lookup.session,
                                    )
                                    .map_err(|error| {
                                        self.error(error, Phase::Commit, DiagnosticCode::Runtime)
                                    })
                                })
                                .transpose()?
                        } else {
                            None
                        };
                        script_prop_updates.push(ScriptPropUpdate {
                            component_id: updated.id.clone(),
                            slot_index,
                            properties: binding.properties.clone(),
                            table,
                        });
                    }
                    Component::UiText(_)
                    | Component::UiImage(_)
                    | Component::UiButton(_)
                    | Component::UiSlider(_)
                    | Component::UiToggle(_)
                    | Component::UiInputField(_)
                    | Component::UiDropdown(_)
                    | Component::UiRect(_) => {
                        if next_overrides.ui.contains_key(&updated.id) {
                            let entries = Arc::make_mut(&mut next_overrides.ui);
                            let entry = entries.get_mut(&updated.id).expect("existing UI override");
                            match (&existing.kind, &updated.kind) {
                                (Component::UiText(before), Component::UiText(after)) => {
                                    if before.text != after.text {
                                        overrides_changed |= entry.text.take().is_some();
                                    }
                                    if before.color != after.color {
                                        overrides_changed |= entry.color.take().is_some();
                                    }
                                    if before.rich_text != after.rich_text {
                                        overrides_changed |= entry.rich_text.take().is_some();
                                    }
                                }
                                (Component::UiImage(before), Component::UiImage(after)) => {
                                    if before.fill != after.fill {
                                        overrides_changed |= entry.fill.take().is_some();
                                    }
                                    if before.color != after.color {
                                        overrides_changed |= entry.color.take().is_some();
                                    }
                                }
                                (Component::UiButton(before), Component::UiButton(after)) => {
                                    if before.interactable != after.interactable {
                                        overrides_changed |= entry.interactable.take().is_some();
                                    }
                                }
                                (Component::UiSlider(before), Component::UiSlider(after)) => {
                                    if before.interactable != after.interactable {
                                        overrides_changed |= entry.interactable.take().is_some();
                                    }
                                    // An authored value or range edit replaces the Play value.
                                    if (before.value, before.min_value, before.max_value)
                                        != (after.value, after.min_value, after.max_value)
                                        || before.whole_numbers != after.whole_numbers
                                    {
                                        overrides_changed |= entry.value.take().is_some();
                                    }
                                }
                                (
                                    Component::UiInputField(before),
                                    Component::UiInputField(after),
                                ) => {
                                    if before.interactable != after.interactable {
                                        overrides_changed |= entry.interactable.take().is_some();
                                    }
                                    // An authored text or length edit replaces the typed text.
                                    // A single-line mode keeps it only if it still fits.
                                    if before.text != after.text
                                        || before.max_length != after.max_length
                                        || before.allows_newlines()
                                            && !after.allows_newlines()
                                            && entry
                                                .text
                                                .as_deref()
                                                .is_some_and(|text| !after.accepts(text))
                                    {
                                        overrides_changed |= entry.text.take().is_some();
                                    }
                                }
                                (Component::UiDropdown(before), Component::UiDropdown(after)) => {
                                    if before.interactable != after.interactable {
                                        overrides_changed |= entry.interactable.take().is_some();
                                    }
                                    // Authored options or value replace the Play ones.
                                    if (&before.options, before.value)
                                        != (&after.options, after.value)
                                    {
                                        overrides_changed |= entry.value.take().is_some();
                                        overrides_changed |= entry.options.take().is_some();
                                    }
                                }
                                (Component::UiRect(before), Component::UiRect(after)) => {
                                    // An authored move or resize replaces the
                                    // script's position and size; an authored
                                    // opacity replaces the script's opacity.
                                    if (
                                        before.anchor_min,
                                        before.anchor_max,
                                        before.offset_min,
                                        before.offset_max,
                                    ) != (
                                        after.anchor_min,
                                        after.anchor_max,
                                        after.offset_min,
                                        after.offset_max,
                                    ) {
                                        overrides_changed |= entry.anchored.take().is_some();
                                        overrides_changed |= entry.size.take().is_some();
                                        if let Some(tweens) = &mut entry.tweens {
                                            overrides_changed |= tweens.position.take().is_some();
                                            overrides_changed |= tweens.size.take().is_some();
                                        }
                                    }
                                    if before.opacity != after.opacity {
                                        overrides_changed |= entry.opacity.take().is_some();
                                        if let Some(tweens) = &mut entry.tweens {
                                            overrides_changed |= tweens.opacity.take().is_some();
                                        }
                                    }
                                    if before.clip_children != after.clip_children {
                                        overrides_changed |= entry.clip_children.take().is_some();
                                    }
                                    if before.follow != after.follow {
                                        overrides_changed |= entry.follow.take().is_some();
                                    }
                                    if entry.tweens.is_some_and(|tweens| tweens.running() == 0) {
                                        entry.tweens = None;
                                    }
                                }
                                _ => unreachable!("component kind checked"),
                            }
                            // Every field: an entry with any Play value stays.
                            if *entry == rot_scene::game_ui::UiOverride::default() {
                                entries.remove(&updated.id);
                            }
                        }
                    }
                    Component::NavAgent(_)
                    | Component::NavLink(_)
                    | Component::NavArea(_)
                    | Component::NavObstacle(_)
                    | Component::TwoBoneIk(_)
                    | Component::LookAt(_)
                    | Component::AiController(_)
                    | Component::BehaviorTree(_)
                    | Component::NetSync(_)
                    | Component::Timeline(_)
                    | Component::UiLayout(_)
                    | Component::Skin { .. }
                    | Component::UiCanvas(_)
                    | Component::AudioSource(_)
                    | Component::AudioListener
                    | Component::KeepAcrossScenes
                    | Component::AudioReverbZone(_)
                    | Component::PostProcessVolume(_)
                    | Component::CameraArea(_)
                    | Component::AnimationPlayer(_)
                    | Component::ParticleSystem(_)
                    | Component::LineRenderer(_)
                    | Component::TrailRenderer(_)
                    | Component::SpriteRenderer(_)
                    | Component::ReflectionProbe(_)
                    | Component::LightProbe(_)
                    | Component::LightProbeVolume(_)
                    | Component::Water(_)
                    | Component::ForceVolume(_)
                    | Component::WindZone(_)
                    | Component::Decal(_) => {}
                    Component::Light2d(_) => {
                        if next_overrides.lights_2d.remove(&updated.id).is_some() {
                            overrides_changed = true;
                        }
                    }
                    Component::LensFlare(_) => {
                        if next_overrides.flares.remove(&updated.id).is_some() {
                            overrides_changed = true;
                        }
                    }
                    // A Mesh collider beside a Path Mesh has its shape.
                    Component::Path(_) | Component::PathMesh(_) => {
                        physics_dirty |= path_meshes;
                    }
                    Component::TargetGroup(group) => {
                        group_edits.push((updated.id.clone(), group.members.clone()));
                    }
                    // The next tick measures with the new box and distances.
                    Component::WorldPart(_) => {}
                }
                *existing = updated.clone();
            }

            let next_hierarchy = Arc::new(next_scene.validate().map_err(invalid_commit)?);
            if colliders_dirty {
                let mut rebuilt_colliders = Vec::new();
                for (owner, object) in next_scene.objects.iter().enumerate() {
                    if next_hierarchy.effectively_enabled[owner] {
                        rebuilt_colliders.extend(
                            object
                                .components
                                .iter()
                                .flat_map(|component| collider_slot(owner, &object.id, component)),
                        );
                    }
                }
                if runtime.kinematic_owner.is_some() {
                    let mut animated_objects = HashSet::new();
                    for animation in world.animations.iter() {
                        animation.for_each_target_index(|index| {
                            animated_objects.insert(index);
                        });
                    }
                    kinematic_owner_component(
                        &next_scene,
                        &next_hierarchy,
                        &world.object_indices,
                        &animated_objects,
                    )
                    .map_err(|error| diag(DiagnosticCode::InvalidOutput, Phase::Commit, &error))?;
                }
                staged_colliders = Some(rebuilt_colliders);
            }
            if !patch.physics_materials.is_empty() {
                // Colliders that name a changed file take its values at once.
                let slots = staged_colliders.as_deref().unwrap_or(&world.colliders);
                for slot in slots {
                    if slot
                        .material
                        .as_ref()
                        .is_some_and(|id| patch.physics_materials.contains_key(id))
                    {
                        let surface = crate::physics::slot_surface(&next_scene, slot)?;
                        collider_materials.push((slot.component_id.clone(), surface));
                    }
                }
            }
            let next_draw_plan = Arc::new(
                ComponentDrawPlan::new(
                    &next_scene,
                    &next_hierarchy,
                    &world.object_indices,
                    runtime.draw_frame.scene().revision,
                    // Sorting Layers join in the sprite table (`SpriteRuntime`).
                    &Default::default(),
                )
                .map_err(invalid_commit)?
                .with_ground(&next_scene, &next_hierarchy, &world.collision_meshes),
            );
            staged_scene = Some(next_scene);
            staged_hierarchy = Some(next_hierarchy);
            staged_draw_plan = Some(next_draw_plan);
            if overrides_changed || next_overrides != *world.visual_overrides {
                staged_overrides = Some(next_overrides);
            }
        }

        if !patch.animator_params.is_empty() {
            let states =
                staged_animator_states.get_or_insert_with(|| world.animator_states.clone());
            let mut scratch = world.pose_scratch.borrow_mut();
            let mut dirty_animators = vec![false; world.animations.len()];
            let mut dirty_transitions = vec![false; world.animations.len()];
            let mut played = animator::shapes::ShapeSet::default();
            for param_patch in &patch.animator_params {
                let comp_id = param_patch.component_id();
                let Some(idx) = world
                    .animations
                    .iter()
                    .position(|anim| anim.component_id == comp_id)
                else {
                    continue;
                };
                let ResolvedAnimatorMode::StateMachine(sm) = &world.animations[idx].mode else {
                    continue;
                };
                let st = &mut states[idx];
                match param_patch {
                    LiveAnimatorParamPatch::SetBool {
                        parameter, value, ..
                    } => {
                        if let Some(&pid) = sm.param_indices.get(parameter) {
                            if matches!(sm.param_defaults[pid], RuntimeParamValue::Bool(_)) {
                                st.params[pid] = RuntimeParamValue::Bool(*value);
                                dirty_animators[idx] = true;
                                dirty_transitions[idx] = true;
                            }
                        }
                    }
                    LiveAnimatorParamPatch::SetFloat {
                        parameter, value, ..
                    } => {
                        if value.is_finite() {
                            if let Some(&pid) = sm.param_indices.get(parameter) {
                                if matches!(sm.param_defaults[pid], RuntimeParamValue::Float(_)) {
                                    st.params[pid] = RuntimeParamValue::Float(*value);
                                    dirty_animators[idx] = true;
                                    dirty_transitions[idx] = true;
                                }
                            }
                        }
                    }
                    LiveAnimatorParamPatch::SetInt {
                        parameter, value, ..
                    } => {
                        if let Some(&pid) = sm.param_indices.get(parameter) {
                            if matches!(sm.param_defaults[pid], RuntimeParamValue::Int(_)) {
                                st.params[pid] = RuntimeParamValue::Int(*value);
                                dirty_animators[idx] = true;
                                dirty_transitions[idx] = true;
                            }
                        }
                    }
                    LiveAnimatorParamPatch::FireTrigger { parameter, .. } => {
                        if let Some(&pid) = sm.param_indices.get(parameter) {
                            if matches!(sm.param_defaults[pid], RuntimeParamValue::Trigger(_)) {
                                st.params[pid] = RuntimeParamValue::Trigger(true);
                                dirty_animators[idx] = true;
                                dirty_transitions[idx] = true;
                            }
                        }
                    }
                    LiveAnimatorParamPatch::PlayState {
                        state, crossfade, ..
                    } => {
                        if crossfade.is_finite()
                            && (0.0..=rot_scene::MAX_TRANSITION_DURATION_SECS).contains(crossfade)
                        {
                            if let Some(&state_index) = sm.state_indices.get(state) {
                                animator::apply_play_state(st, state_index, f64::from(*crossfade));
                                dirty_animators[idx] = true;
                                dirty_transitions[idx] = false;
                            }
                        }
                    }
                }
            }
            for (idx, &dirty) in dirty_animators.iter().enumerate() {
                if !dirty {
                    continue;
                }
                if dirty_transitions[idx] {
                    if let ResolvedAnimatorMode::StateMachine(sm) = &world.animations[idx].mode {
                        animator::evaluate_transitions(sm, &mut states[idx]);
                    }
                }
                let target = staged_local
                    .get_or_insert_with(|| world.spare_local.clone_from(&world.local_transforms));
                if let ResolvedAnimatorMode::StateMachine(sm) = &world.animations[idx].mode {
                    states[idx].step_from_pose(0.0, target);
                    animator::sample_state_machine(
                        sm,
                        &states[idx],
                        &world.authored_transforms,
                        &mut scratch,
                        target,
                    )
                    .map_err(|error| {
                        diag(
                            DiagnosticCode::InvalidOutput,
                            Phase::Commit,
                            &error.to_string(),
                        )
                    })?;
                    states[idx].apply_from_pose(target);
                    sm.touched_objects.iter().for_each(|&obj| {
                        transformed_owners.push(obj);
                    });
                    if let Some(shapes) = &world.animations[idx].shapes {
                        let scene = staged_scene.as_ref().unwrap_or(&world.scene);
                        shapes.play(
                            &world.animations[idx],
                            &states[idx],
                            None,
                            scene,
                            &mut played,
                        );
                    }
                }
            }
            if !played.is_empty() {
                let scene = staged_scene.as_ref().unwrap_or(&world.scene);
                let overrides =
                    staged_overrides.get_or_insert_with(|| world.visual_overrides.as_ref().clone());
                played.write_over(&mut overrides.shapes, scene);
            }
        }
        for (component_id, looping, speed) in &animator_updates {
            let animations = staged_animations.get_or_insert_with(|| (*world.animations).clone());
            let states =
                staged_animator_states.get_or_insert_with(|| world.animator_states.clone());
            if let Some((idx, animation)) = animations
                .iter_mut()
                .enumerate()
                .find(|(_, anim)| anim.component_id == *component_id)
            {
                if let ResolvedAnimatorMode::SingleClip { looping: l, .. } = &mut animation.mode {
                    *l = *looping;
                }
                states[idx].playback_speed = *speed;
            }
        }

        // Two Bone IK follows an authored move or edit made during Play.
        let ik_patched = patch.components.iter().any(|(_, component)| {
            matches!(
                component.kind,
                Component::TwoBoneIk(_) | Component::LookAt(_)
            )
        });
        let mut staged_ik = None;
        if ik_patched || (!world.two_bone_ik.is_empty() && staged_local.is_some()) {
            let hierarchy = staged_hierarchy.as_deref().unwrap_or(&world.hierarchy);
            let mut ik = world.two_bone_ik.clone();
            if ik_patched {
                ik.sync(
                    staged_scene.as_ref().unwrap_or(&world.scene),
                    hierarchy,
                    &world.object_indices,
                );
                for (_, component) in &patch.components {
                    ik.forget_weight(&component.id);
                }
            }
            let physics = world.physics.as_ref().map(|physics| physics.borrow());
            let solved = ik.step(
                &PoseTick {
                    committed: &world.local_transforms,
                    parents: &hierarchy.parents,
                    weights: None,
                    looks: None,
                    physics: physics.as_deref(),
                    dt: 0.0,
                    ease: &animators_ease(
                        staged_animator_states
                            .as_deref()
                            .unwrap_or(&world.animator_states),
                    ),
                },
                |owner| hierarchy.effectively_enabled[owner],
                &mut staged_local,
            );
            drop(physics);
            ik.commit(solved);
            staged_ik = Some(ik);
        }

        if staged_local.is_none()
            && staged_scene.is_none()
            && staged_animator_states.is_none()
            && staged_animations.is_none()
            && staged_ik.is_none()
            && patch.audio_values.is_empty()
        {
            return Ok(false);
        }

        let eff_scene = staged_scene.as_ref().unwrap_or(&world.scene);
        let eff_hierarchy = staged_hierarchy.as_ref().unwrap_or(&world.hierarchy);
        let eff_colliders = staged_colliders.as_deref().unwrap_or(&world.colliders);
        let eff_draw_plan = staged_draw_plan.as_ref().unwrap_or(&world.draw_plan);
        let eff_local = staged_local.as_deref().unwrap_or(&world.local_transforms);
        let eff_overrides = staged_overrides.as_ref().unwrap_or(&world.visual_overrides);

        let (next_world, next_rot, next_draw) = world.resolve_staged_transforms(
            eff_scene,
            eff_hierarchy,
            eff_colliders,
            eff_draw_plan,
            eff_local,
            eff_overrides,
        )?;
        let rebuilt_physics = if physics_dirty {
            let prev_physics = world.physics.as_ref().map(|p| p.borrow());
            Some(
                PhysicsState::rebuild_preserving_velocities(
                    prev_physics.as_deref(),
                    eff_scene,
                    eff_hierarchy,
                    eff_local,
                    &next_world,
                    &next_rot,
                    eff_colliders,
                    &world.collision_meshes,
                    self.limits.fixed_dt,
                    !world.scripts.is_empty(),
                    CollisionLayers {
                        settings: runtime.scene_flow.physics_settings(),
                        overrides: layers.as_deref(),
                    },
                    &[],
                )?
                .map(|p| Rc::new(RefCell::new(p))),
            )
        } else {
            None
        };
        let next_commit = runtime.commit_revision.checked_add(1).ok_or_else(|| {
            diag(
                DiagnosticCode::CommitExhausted,
                Phase::Commit,
                "commit revision exhausted; Reset before continuing",
            )
        })?;
        self.check_cancelled()?;

        let world_mut = runtime
            .component_world
            .as_mut()
            .expect("component world checked above");
        runtime.draw_frame = next_draw;
        let colliders_changed = staged_colliders.is_some();
        if let Some(next_scene) = staged_scene {
            let ai_metadata_changed = !patch.object_enabled.is_empty()
                || !patch.object_tags.is_empty()
                || patch.components.iter().any(|(_, component)| {
                    matches!(
                        component.kind,
                        Component::AiController(_)
                            | Component::BehaviorTree(_)
                            | Component::NavAgent(_)
                    )
                });
            if ai_metadata_changed {
                let agents = NavAgentSlot::collect(&next_scene);
                world_mut.ai.sync(
                    &world_mut.scene,
                    &next_scene,
                    staged_hierarchy.as_deref().unwrap_or(&world_mut.hierarchy),
                    &world_mut.object_indices,
                    &agents,
                    &mut world_mut.nav,
                );
                world_mut.nav_agents = agents;
            }
            world_mut.scene = Arc::new(next_scene);
            world_mut.timeline.sync(&world_mut.scene);
        }
        if let Some(next_hierarchy) = staged_hierarchy {
            world_mut.lifecycle_pending |=
                world_mut.modules.is_some() && !patch.object_enabled.is_empty();
            world_mut.hierarchy = next_hierarchy;
        }
        if let Some(next_colliders) = staged_colliders {
            world_mut.colliders = Arc::new(next_colliders);
        }
        if let Some(next_draw_plan) = staged_draw_plan {
            world_mut.draw_plan = next_draw_plan;
        }
        if let Some(next_overrides) = staged_overrides {
            world_mut.visual_overrides = Arc::new(next_overrides);
        }
        let local_changed = staged_local.is_some();
        if let Some(next_local) = staged_local {
            let prev_local =
                std::mem::replace(&mut world_mut.local_transforms, Arc::new(next_local));
            if let Ok(vec) = Arc::try_unwrap(prev_local) {
                world_mut.spare_local.put(vec);
            }
        }
        let prev_world = std::mem::replace(&mut world_mut.world_matrices, Arc::new(next_world));
        if let Ok(vec) = Arc::try_unwrap(prev_world) {
            world_mut.spare_world.put(vec);
        }
        let prev_rot = std::mem::replace(&mut world_mut.world_rotations, Arc::new(next_rot));
        if let Ok(vec) = Arc::try_unwrap(prev_rot) {
            world_mut.spare_rotations.put(vec);
        }
        world_mut.layer_overrides = layers;
        if let Some(next_physics) = rebuilt_physics {
            world_mut.physics = next_physics;
        } else if let Some(physics) = world_mut.physics.as_ref() {
            let mut physics = physics.borrow_mut();
            if !patch.object_layers.is_empty() {
                physics.sync_collision_layers(
                    &world_mut.scene,
                    CollisionLayers {
                        settings: runtime.scene_flow.physics_settings(),
                        overrides: world_mut.layer_overrides.as_deref(),
                    },
                );
            }
            for (component, surface) in collider_materials {
                physics.set_collider_material(&component, surface);
            }
            if !transformed_owners.is_empty() {
                physics.sync_modified_owners(
                    &world_mut.scene,
                    &world_mut.hierarchy,
                    &world_mut.local_transforms,
                    &world_mut.world_matrices,
                    &world_mut.world_rotations,
                    &world_mut.colliders,
                    &world_mut.collision_meshes,
                    &transformed_owners,
                )?;
            }
        }
        if let Some(next_anim_states) = staged_animator_states {
            world_mut.animator_states = next_anim_states;
        }
        if let Some(next_anims) = staged_animations {
            world_mut.animations = Arc::new(next_anims);
        }
        if let Some(ik) = staged_ik {
            world_mut.two_bone_ik = ik;
        }
        world_mut.prune_loose();
        NavRuntime::settle(world_mut);
        let _ = animator_updates;
        for (object, &enabled) in &patch.object_enabled {
            world_mut.net_sync.set_hidden_enabled(object, enabled);
        }
        if !script_prop_updates.is_empty() {
            let authoring_mut = Arc::make_mut(&mut runtime.authoring);
            for update in &script_prop_updates {
                if let Some(binding) = authoring_mut.bindings.get_mut(&update.component_id) {
                    binding.properties.clone_from(&update.properties);
                }
            }
        }
        if let Some(mut mods) = modules {
            if local_changed {
                if let Some(batch) = &mods.batch {
                    batch.resync_poses.set(true);
                }
            }
            for update in &script_prop_updates {
                if let (Some(slot_idx), Some(table)) = (update.slot_index, &update.table) {
                    if let Some(module) = mods.instances[slot_idx].as_mut() {
                        module.set_props(table.clone());
                    }
                    if let Some(batch) = &mods.batch {
                        batch.update_slot_props(slot_idx, table).map_err(|error| {
                            self.error(error, Phase::Commit, DiagnosticCode::Runtime)
                        })?;
                    }
                }
            }
            if !script_prop_updates.is_empty()
                || !patch.object_enabled.is_empty()
                || !patch.object_names.is_empty()
                || !patch.object_tags.is_empty()
                || !patch.object_layers.is_empty()
                || !patch.components.is_empty()
                || patch.gameplay_camera.is_some()
            {
                mods.lookup.session.update_templates(&world_mut.scene);
                let updated_slots: Arc<Vec<SlotMeta>> = if script_prop_updates.is_empty() {
                    Arc::clone(&mods.lookup.slots)
                } else {
                    let mut slots = (*mods.lookup.slots).clone();
                    for update in &script_prop_updates {
                        if let Some(slot_idx) = update.slot_index {
                            slots[slot_idx].properties = Arc::new(update.properties.clone());
                        }
                    }
                    Arc::new(slots)
                };
                let vehicle_patched = patch
                    .components
                    .iter()
                    .any(|(_, component)| matches!(component.kind, Component::Vehicle(_)));
                let protections = if colliders_changed || ik_patched || vehicle_patched {
                    let mut p =
                        runtime
                            .kinematic_owner
                            .as_ref()
                            .map_or_else(HashMap::new, |owner| {
                                owner.protected_component_transforms(
                                    &runtime.authoring,
                                    &world_mut.object_indices,
                                    &world_mut.hierarchy,
                                    &world_mut.colliders,
                                )
                            });
                    for animation in world_mut.animations.iter() {
                        animation.for_each_target_index(|idx| {
                            p.insert(idx, "an Animator controls this Transform".into());
                        });
                    }
                    p.extend(
                        world_mut
                            .two_bone_ik
                            .protected()
                            .map(|(index, why)| (index, why.into())),
                    );
                    p.extend(super::physics::vehicle::wheel_protections(
                        &world_mut.scene,
                        &world_mut.hierarchy,
                    ));
                    p
                } else {
                    mods.lookup.raw_protections()
                };
                mods.lookup = Rc::new(ObjectLookup::new(
                    Rc::clone(&mods.lookup.session),
                    Arc::clone(&world_mut.scene),
                    &world_mut.hierarchy,
                    Arc::clone(&world_mut.object_indices),
                    protections,
                    updated_slots,
                ));
            }
        }
        // An edited group takes its new list; a member moved by hand
        // carries its group with it.
        for (id, members) in &group_edits {
            world_mut.target_groups.edited(id, members);
        }
        world_mut.place_target_groups(&mut runtime.draw_frame)?;
        // A live edit keeps the holding area; the next tick tests again.
        world_mut
            .update_camera_area(&mut runtime.draw_frame, false)
            .map_err(invalid_commit)?;
        world_mut.publish_chase_cameras(
            &mut runtime.draw_frame,
            previous_chase.as_ref(),
            0.0,
            None,
        );
        if let Some(presentation) = camera_presentation {
            presentation.commit(&mut runtime.draw_frame, world_mut, None);
        }
        runtime.script_logs.clear();
        runtime.commit_revision = next_commit;
        world_mut.publish_object_layers(
            &mut runtime.draw_frame,
            runtime.scene_flow.physics_settings(),
        );
        world_mut.publish_particles(
            &mut runtime.draw_frame,
            &mut runtime.script_logs,
            0.0,
            runtime.scene_flow.time(),
            runtime.scene_flow.wind_now(),
            &[],
            &[],
            &[],
        );
        runtime
            .draw_frame
            .set_shader_time(runtime.scene_flow.time() as f32);
        world_mut.publish_fade(&mut runtime.draw_frame);
        runtime.publish_ui_text();
        runtime.scene_flow.publish_post(&mut runtime.draw_frame);
        let commands = runtime.source_audio.commit(
            runtime.draw_frame.audio().map(AsRef::as_ref),
            &self.sound_durations,
            0.0,
            &patch.audio_values,
            runtime.scene_flow.mixer(),
            runtime.scene_flow.mixer().paused
                || runtime.ui_session.paused
                || runtime.scene_flow.scale() == 0.0,
        );
        runtime
            .source_audio
            .publish_motion(&mut runtime.draw_frame, 0.0, None);
        runtime.audio_batch = (!commands.is_empty()).then_some(super::AudioBatch {
            tick: runtime.tick,
            commit_revision: next_commit,
            commands,
            cues: Vec::new(),
        });
        Ok(true)
    }

    /// Replace all live instances of one baked file as a unit. Their module
    /// locals restart, while the committed tick and owner transforms are retained.
    /// Legacy file scripts keep their Reset-only admission.
    pub fn reload_component_source(
        &mut self,
        runtime: &mut Runtime,
        source_id: &str,
        source: BehaviorSource,
    ) -> Result<bool, Diagnostic> {
        self.replace_component_source(runtime, source_id, source, None)
    }

    /// Reload a captured file by baked ID and exact project asset provenance.
    pub fn reload_component_file(
        &mut self,
        runtime: &mut Runtime,
        source_id: &str,
        file: ScriptFile,
    ) -> Result<bool, Diagnostic> {
        let Some(captured) = runtime
            .component_scene()
            .and_then(|scene| scene.script_files.get(source_id))
        else {
            return Ok(false);
        };
        if captured.asset_id != file.asset_id {
            return Err(diag(
                DiagnosticCode::InvalidAuthoring,
                Phase::Setup,
                "Replacement Lua file does not match the captured project asset",
            ));
        }
        file.validate().map_err(|error| {
            diag(
                DiagnosticCode::InvalidAuthoring,
                Phase::Setup,
                &error.to_string(),
            )
        })?;
        let source = file.compatibility_source(ScriptMovement::Ordinary);
        self.replace_component_source(runtime, source_id, source, Some(&file.path))
    }

    fn replace_component_source(
        &mut self,
        runtime: &mut Runtime,
        source_id: &str,
        source: BehaviorSource,
        file_path: Option<&str>,
    ) -> Result<bool, Diagnostic> {
        self.replace_component_sources(
            runtime,
            &BTreeMap::from([(source_id.to_owned(), (source, file_path.map(str::to_owned)))]),
        )
    }

    /// Reload an Assets module and every live instance that depends on it.
    pub fn reload_project_module(
        &mut self,
        runtime: &mut Runtime,
        file: ScriptFile,
    ) -> Result<bool, Diagnostic> {
        file.validate().map_err(|error| {
            diag(
                DiagnosticCode::InvalidAuthoring,
                Phase::Setup,
                &error.to_string(),
            )
        })?;
        let path = file.path.clone();
        if !path.starts_with("Assets/") || !path.ends_with(".lua") {
            return Err(diag(
                DiagnosticCode::InvalidAuthoring,
                Phase::Setup,
                "Invalid project Lua module path",
            ));
        }
        if runtime.component_world.is_none() {
            return Ok(false);
        }
        let affected = self.project_modules.borrow().invalidated(&path);
        let sources = affected
            .iter()
            .filter_map(|id| {
                let source = runtime.authoring.sources.get(id)?.clone();
                let path = source.label.clone();
                Some((id.clone(), (source, path)))
            })
            .collect();
        let previous = self.project_modules.borrow().clone();
        {
            let mut state = self.project_modules.borrow_mut();
            state.invalidate(&affected);
            state.files.insert(path.clone(), file);
        }
        match self.replace_component_sources(runtime, &sources) {
            Ok(_) => {
                if let Some(debugger) = self.debugger.borrow_mut().as_mut() {
                    debugger.reload_module(&self.project_modules.borrow().files[&path]);
                }
                Ok(true)
            }
            Err(error) => {
                *self.project_modules.borrow_mut() = previous;
                Err(error)
            }
        }
    }

    fn replace_component_sources(
        &mut self,
        runtime: &mut Runtime,
        sources: &BTreeMap<String, (BehaviorSource, Option<String>)>,
    ) -> Result<bool, Diagnostic> {
        let calls = script_calls(runtime);
        let result = self.replace_live_sources(runtime, sources);
        settle_calls(runtime, calls, result.is_err());
        result
    }

    fn replace_live_sources(
        &mut self,
        runtime: &mut Runtime,
        sources: &BTreeMap<String, (BehaviorSource, Option<String>)>,
    ) -> Result<bool, Diagnostic> {
        let Some(world) = &runtime.component_world else {
            return Ok(false);
        };
        let Some(modules) = world.modules.clone() else {
            return Ok(false);
        };
        let mut modules = modules.borrow_mut();
        modules.validate(self, runtime.tick)?;
        let affected_indices: Vec<usize> = modules
            .instances
            .iter()
            .enumerate()
            .filter_map(|(idx, slot_opt)| slot_opt.as_ref().map(|_| idx))
            .filter(|&index| {
                let slot = &world.scripts[index];
                sources.contains_key(&runtime.authoring.bindings[&slot.component_id].source_id)
            })
            .collect();
        if affected_indices.is_empty() {
            return Ok(false);
        }
        let input = Rc::new(
            ValidatedActionFrame::neutral(runtime.input_bindings.actions())
                .map_err(|error| {
                    diag(
                        DiagnosticCode::InvalidInput,
                        Phase::Setup,
                        &error.to_string(),
                    )
                })?
                .with_devices(
                    Arc::clone(&runtime.input_bindings),
                    runtime.gamepad_connected,
                )
                .with_input_device(runtime.input_device()),
        );
        self.begin()?;
        self.begin_debug(
            runtime.tick,
            runtime.tick,
            runtime.commit_revision,
            runtime.commit_revision,
            true,
        );
        let queries = self
            .query_invocation_component(
                || world.query_snapshot(),
                true,
                &runtime.authoring,
                runtime.tick,
                runtime.draw_frame.scene().revision,
                runtime.kinematic_owner.as_ref(),
            )?
            .expect("component reload can run persistent queries");
        let audio_cues = world.audio_requests.as_ref().map(audio::CueRequests::trial);
        let trial_events = Rc::new(RefCell::new(EventBus::new_trial(
            modules.events.borrow().next_id(),
        )));
        let trial_coroutines = Rc::new(RefCell::new(CoroutineScheduler::new_trial(
            world.scripts.len(),
            modules.coroutines.borrow().next_id(),
        )));
        let animator_states_empty =
            (!world.animations.is_empty()).then(|| world.animator_states.clone());
        let globals = runtime.scene_flow.globals_transaction(&self.lua);
        let callback = CurrentCallback::new(
            &self.lua,
            CallbackContext {
                capture: self.script_capture().cloned(),
                input,
                lookup: &modules.lookup,
                transforms: &world.local_transforms,
                world_matrices: &world.world_matrices,
                world_rotations: &world.world_rotations,
                visual_overrides: &world.visual_overrides,
                animations: &world.animations,
                animator_states: Arc::new(animator_states_empty.unwrap_or_default()),
                physics: world.physics.clone(),
                layer_overrides: world.layer_overrides.clone(),
                fixed_dt: self.limits.fixed_dt * runtime.time_scale(),
                fixed_frame: runtime.tick,
                scene: runtime
                    .scene_flow
                    .snapshot(runtime.scene_flow.time(), self.limits.fixed_dt),
                queries: &queries,
                audio_sources: Arc::clone(&runtime.source_audio.states),
                beat_clock: runtime.source_audio.beat.clock,
                playing_particles: world.particles.playing(),
                ribbon_states: world.particles.ribbon_states(),
                sprite_states: world.sprites.states(),
                two_bone_ik_weights: Arc::clone(world.two_bone_ik.weights()),
                look_at: Arc::clone(world.two_bone_ik.looks()),
                loose: Arc::clone(&world.loose),
                blackboards: Arc::clone(world.ai.trees.boards()),
                noise_room: world.ai.trees.noise_room(),
                target_groups: Arc::clone(world.target_groups.members()),
                nav: Arc::clone(&world.nav.states),
                nav_queries: crate::navigation::NavQueries::for_world(world),
                timelines: Arc::clone(&world.timeline.states),
                audio: audio_cues
                    .as_ref()
                    .map(|trial| trial.context(&runtime.authoring)),
                events: Some(Rc::clone(&trial_events)),
                coroutines: Some(Rc::clone(&trial_coroutines)),
                host_per_slot: Some(Rc::clone(&modules.host_per_slot)),
                calls: Some(Rc::clone(&modules.calls)),
                batch_state: None,
                batch_slots: None,
                chase_cameras: runtime.draw_frame.chase_camera_samples().cloned(),
            },
        );
        let mut replacements = Vec::new();
        let mut staged_transforms = None;
        for &index in &affected_indices {
            let slot = &world.scripts[index];
            let binding = &runtime.authoring.bindings[&slot.component_id];
            let source_id = binding.source_id.as_str();
            let (source, file_path) = &sources[source_id];
            let file_path = file_path.as_deref();
            let describe_reload_error = |mut error: Diagnostic| {
                if let Some(path) = file_path.or(source.label.as_deref()) {
                    let location = error
                        .line
                        .map_or_else(|| path.to_owned(), |line| format!("{path}:{line}"));
                    error.message =
                        super::bounded_message(&format!("{location}: {}", error.message));
                }
                error
            };
            callback.set_active_slot(index);
            let stage = (|| {
                source.validate().map_err(|error| {
                    diag(
                        DiagnosticCode::InvalidAuthoring,
                        Phase::Setup,
                        &error.to_string(),
                    )
                })?;
                if file_path.is_none()
                    && (world.scene.script_files.contains_key(source_id)
                        || !lua_component::legacy_file_source(source_id, source))
                {
                    return Err(diag(
                        DiagnosticCode::UnsupportedBackend,
                        Phase::Compile,
                        "Replacement must be a file-backed Lua component",
                    ));
                }
                let kinematic = slot.movement == ScriptMovement::KinematicSphere;
                let mut module = self.load_component_instance(
                    source_id,
                    source,
                    &binding.properties,
                    kinematic,
                    &modules.lookup.session,
                )?.ok_or_else(|| diag(DiagnosticCode::InvalidOutput, Phase::Module,
                    "A live Lua component must define a lifecycle, update, or physics event callback"))?;
                let original = &world.local_transforms[slot.owner_index];
                let implicit = if slot.active {
                    module.lifecycle(self, original, Lifecycle::Enable)?
                } else {
                    None
                };
                if kinematic {
                    if let Some(output) = &implicit {
                        queries
                            .validate_kinematic_output(&slot.component_id, original, output)
                            .map_err(|message| {
                                diag(DiagnosticCode::InvalidOutput, Phase::Output, &message)
                            })?;
                    }
                }
                callback.flush_transform_writes(
                    &world.local_transforms,
                    &mut staged_transforms,
                    slot.owner_index,
                    implicit,
                );
                module.source_hash.clone_from(&self.cache[source_id].hash);
                module.call.set_source_hash(&module.source_hash);
                module.last_attempt = runtime.tick;
                Ok(module)
            })();
            let module = stage.map_err(|error| {
                describe_reload_error(error.context(&slot.component_id, binding, Some(source)))
            })?;
            replacements.push((index, module));
        }
        let scene_writes = callback.take_scene_writes();
        let staged_globals = globals
            .stage()
            .map_err(|error| self.error(error, Phase::Commit, DiagnosticCode::InvalidOutput))?;
        let writes = callback.finish_writes(&world.local_transforms, &mut staged_transforms);
        let edits = callback.take_topology();
        let cursor = callback.cursor_writes();
        let binding_command = callback.take_binding_command();
        drop(callback);
        let mut positioned = audio_cues.map_or_else(Vec::new, audio::CueTrial::take);
        positioned.retain(|cue| cue.position.is_some());
        let (trial_overrides, _) = build_trial_overrides(
            &world.visual_overrides,
            writes.as_ref(),
            Some(&modules.lookup),
        );
        let layer_overrides = stage_layer_overrides(
            &world.scene,
            world.layer_overrides.as_ref(),
            writes.as_ref(),
        );
        let scene_with_enabled = scene_with_write_toggles(&world.scene, writes.as_ref());
        let rebuilt = if !edits.is_empty() || scene_with_enabled.is_some() {
            world
                .rebuild_population(
                    self,
                    edits,
                    scene_with_enabled.map(Cow::Owned),
                    staged_transforms
                        .as_deref()
                        .unwrap_or(&world.local_transforms),
                    &trial_overrides,
                    &runtime.authoring,
                    &modules.lookup.session,
                    &modules.lookup.slots,
                    runtime.draw_frame.scene().revision,
                    writes
                        .as_ref()
                        .map_or(&EMPTY_FROM_POSE, |writes| &writes.animators_from_pose),
                    Vec::new,
                )
                .map_err(|mut error| {
                    if let Some((source, path)) = error
                        .binding_id
                        .as_deref()
                        .and_then(|id| runtime.authoring.bindings.get(id))
                        .and_then(|binding| sources.get(&binding.source_id))
                    {
                        error.source_hash = Some(super::source_hash(&source.text).into_boxed_str());
                        if let Some(path) = path.as_deref().or(source.label.as_deref()) {
                            error.message =
                                super::bounded_message(&format!("{path}: {}", error.message));
                        }
                    }
                    error
                })?
        } else {
            None
        };
        if rebuilt.is_none() {
            if let Some(trial) = staged_transforms {
                world.resolve_staged_transforms(
                    &world.scene,
                    &world.hierarchy,
                    &world.colliders,
                    &world.draw_plan,
                    &trial,
                    &trial_overrides,
                )?;
            }
        }
        let camera_writes = writes.as_ref().map(|writes| &writes.cameras);
        let camera_update =
            CameraReload::stage(camera_writes, world, runtime.draw_frame.scene().revision)
                .map_err(invalid_commit)?;
        let audio_command_pending = !positioned.is_empty()
            || writes
                .as_ref()
                .is_some_and(|writes| !writes.audio.is_empty());
        let particle_commands = writes
            .as_ref()
            .map_or(&[][..], |writes| writes.particles.as_slice());
        let next_effect_commit = (audio_command_pending || !particle_commands.is_empty())
            .then(|| {
                runtime.commit_revision.checked_add(1).ok_or_else(|| {
                    diag(
                        DiagnosticCode::CommitExhausted,
                        Phase::Commit,
                        "commit revision exhausted; Reset before continuing",
                    )
                })
            })
            .transpose()?;
        self.check_cancelled()?;
        let merged_events = Rc::try_unwrap(trial_events)
            .expect("callback dropped")
            .into_inner();
        let merged_coroutines = Rc::try_unwrap(trial_coroutines)
            .expect("callback dropped")
            .into_inner();
        {
            let mut events = modules.events.borrow_mut();
            let mut coroutines = modules.coroutines.borrow_mut();
            for &index in &affected_indices {
                events.prune_module(index);
                coroutines.prune_module(index);
            }
            events.merge_from(merged_events);
            coroutines.merge_from(merged_coroutines);
        }
        let modules_ref = &mut *modules;
        let hosts = Rc::make_mut(&mut modules_ref.host_per_slot);
        modules_ref
            .pending_spawn_start
            .retain(|index| !affected_indices.contains(index));
        for (index, module) in replacements {
            hosts[index] = Some(module.host.clone());
            modules_ref.calls.publish(index, Some(&module));
            modules_ref.instances[index] = Some(module);
        }
        modules_ref.max_attempt = modules_ref
            .instances
            .iter()
            .flatten()
            .map(|module| module.last_attempt)
            .max()
            .unwrap_or(0);
        modules_ref.batch =
            lua_component::BatchState::try_build(self, &modules_ref.instances, &world.scripts)
                .map_err(|e| self.error(e, Phase::Module, DiagnosticCode::Runtime))?;
        let authoring = Arc::make_mut(&mut runtime.authoring);
        for (id, (source, _)) in sources {
            authoring.sources.insert(id.clone(), source.clone());
        }
        cursor.apply(&mut runtime.cursor);
        if let Some(CameraReload {
            scene,
            draw_plan,
            overrides,
            mut draw,
        }) = camera_update
        {
            let switch = camera_writes.and_then(|writes| writes.switch.as_ref());
            let presentation = CameraPresentation::stage(&runtime.draw_frame, switch, false);
            let world = runtime.component_world.as_mut().expect("component reload");
            if !Arc::ptr_eq(&scene, &world.scene) {
                modules.lookup = Rc::new(ObjectLookup::new(
                    Rc::clone(&modules.lookup.session),
                    Arc::clone(&scene),
                    &world.hierarchy,
                    Arc::clone(&world.object_indices),
                    modules.lookup.raw_protections(),
                    Arc::clone(&modules.lookup.slots),
                ));
            }
            world.scene = scene;
            world.timeline.sync(&world.scene);
            world.visual_overrides = Arc::new(overrides);
            world.draw_plan = draw_plan;
            // A holding area stays over the new priorities.
            world
                .update_camera_area(&mut draw, false)
                .map_err(invalid_commit)?;
            world.publish_chase_cameras(
                &mut draw,
                runtime.draw_frame.chase_camera_samples(),
                0.0,
                None,
            );
            if let Some(presentation) = presentation {
                presentation.commit(&mut draw, world, switch);
            }
            runtime.draw_frame = draw;
        }
        if let Some(layers) = layer_overrides {
            let world = runtime.component_world.as_mut().expect("component reload");
            world.layer_overrides = Some(layers);
            if let Some(physics) = &world.physics {
                physics.borrow_mut().sync_collision_layers(
                    &world.scene,
                    CollisionLayers {
                        settings: runtime.scene_flow.physics_settings(),
                        overrides: world.layer_overrides.as_deref(),
                    },
                );
            }
        }
        runtime
            .scene_flow
            .commit_saved_bindings(binding_command.as_ref(), None);
        if let Some(command) = binding_command {
            if command == BindingCommand::Reset {
                runtime.input_bindings = Arc::new(runtime.input_bindings.reset());
            }
            runtime.binding_command = Some(command);
        }
        runtime
            .component_world
            .as_mut()
            .expect("component reload")
            .publish_object_layers(
                &mut runtime.draw_frame,
                runtime.scene_flow.physics_settings(),
            );
        runtime
            .component_world
            .as_mut()
            .expect("component reload")
            .publish_particles(
                &mut runtime.draw_frame,
                &mut runtime.script_logs,
                0.0,
                runtime.scene_flow.time(),
                runtime.scene_flow.wind_now(),
                particle_commands,
                writes
                    .as_ref()
                    .map_or(&[], |writes| writes.sprites.as_slice()),
                &[],
            );
        if let (Some(world), Some(writes)) = (runtime.component_world.as_mut(), writes.as_ref()) {
            world.ai.trees.wait_noises(&writes.noises);
        }
        runtime
            .draw_frame
            .set_shader_time(runtime.scene_flow.time() as f32);
        runtime
            .component_world
            .as_ref()
            .expect("component reload")
            .publish_fade(&mut runtime.draw_frame);
        runtime.publish_ui_text();
        runtime.scene_flow.publish_post(&mut runtime.draw_frame);
        if let Some(commit_revision) = next_effect_commit {
            let commands = runtime.source_audio.commit(
                runtime.draw_frame.audio().map(AsRef::as_ref),
                &self.sound_durations,
                0.0,
                writes
                    .as_ref()
                    .map_or(&[], |writes| writes.audio.as_slice()),
                runtime.scene_flow.mixer(),
                runtime.scene_flow.mixer().paused
                    || runtime.ui_session.paused
                    || runtime.scene_flow.scale() == 0.0,
            );
            runtime.commit_revision = commit_revision;
            runtime
                .source_audio
                .publish_motion(&mut runtime.draw_frame, 0.0, None);
            runtime.audio_batch =
                (!(positioned.is_empty() && commands.is_empty())).then_some(super::AudioBatch {
                    commit_revision,
                    tick: runtime.tick,
                    commands,
                    cues: positioned,
                });
        }
        runtime.scene_flow.commit(scene_writes);
        // A language set in this pass shows in the frame it produced.
        runtime.publish_ui_text();
        runtime.scene_flow.publish_post(&mut runtime.draw_frame);
        globals.commit(staged_globals);
        Ok(true)
    }

    /// Initialize a native flat-array runtime directly from an authored/baked `ComponentScene`.
    pub fn reset_component(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
    ) -> Result<Runtime, Diagnostic> {
        self.reset_component_with_gamepad(scene, revision, false)
    }

    pub fn reset_component_with_gamepad(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
        gamepad_connected: bool,
    ) -> Result<Runtime, Diagnostic> {
        self.reset_component_with_session(
            scene,
            revision,
            gamepad_connected,
            super::SceneSession::new(Vec::new(), scene.id.clone()),
        )
    }

    pub fn reset_component_with_session(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
        gamepad_connected: bool,
        session: super::SceneSession,
    ) -> Result<Runtime, Diagnostic> {
        self.reset_component_scene(scene, revision, gamepad_connected, session, None)
    }

    /// Install prevalidated authoring and draw data, then initialize Lua and physics on this thread.
    pub fn reset_prepared_component(
        &mut self,
        prepared: &PreparedComponentScene,
        gamepad_connected: bool,
        session: Option<super::SceneSession>,
    ) -> Result<Runtime, Diagnostic> {
        self.reset_component_scene(
            &prepared.scene,
            prepared.revision,
            gamepad_connected,
            session
                .unwrap_or_else(|| super::SceneSession::new(Vec::new(), prepared.scene.id.clone())),
            Some(prepared),
        )
    }

    fn reset_component_scene(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
        gamepad_connected: bool,
        session: super::SceneSession,
        prepared: Option<&PreparedComponentScene>,
    ) -> Result<Runtime, Diagnostic> {
        let own;
        let mut session = session;
        let scene = match &self.addressed {
            Some(all) => {
                own = component_assets::scene_with(all, scene, prepared, &mut session);
                &*own
            }
            None => scene,
        };
        let mut candidate = super::lua_modules::ProjectModules::default();
        candidate.files.clone_from(&scene.script_modules);
        let previous =
            std::mem::replace(&mut self.project_modules, Rc::new(RefCell::new(candidate)));
        let result =
            self.initialize_component(scene, revision, gamepad_connected, session, prepared);
        if result.is_err() {
            self.project_modules = previous;
        } else if let Some(debugger) = self.debugger.borrow_mut().as_mut() {
            debugger.load_modules(&scene.script_modules);
        }
        result
    }

    fn initialize_component(
        &mut self,
        scene: &ComponentScene,
        revision: u64,
        gamepad_connected: bool,
        session: super::SceneSession,
        prepared: Option<&PreparedComponentScene>,
    ) -> Result<Runtime, Diagnostic> {
        use component_prepared::{
            component_draw_plan, grounded_plan, initial_draw_frame, object_indices,
            validated_hierarchy, world_transforms,
        };

        if !session.is_scene_change() {
            // A new Play session, not a scene change: warn afresh.
            self.debug_warned = Rc::default();
            self.script_profile.new_session();
        }
        let mut scene_flow = super::scene_flow::SceneFlow::new(session);
        scene_flow.seed_assets(self.addressed.clone());
        let start = self.start_meshes(&scene_flow);
        scene_flow.seed_kept(scene);
        scene_flow.seed_post(scene.post_process.clone());
        scene_flow.seed_wind(scene.wind);
        scene_flow.seed_debug(self.debug_draw, Rc::clone(&self.debug_warned));
        let globals = scene_flow.globals_transaction(&self.lua);
        let hierarchy = match prepared {
            Some(prepared) => Arc::clone(&prepared.hierarchy),
            None => validated_hierarchy(scene)?,
        };
        self.component_cache
            .seed_random()
            .map_err(|error| self.error(error, Phase::Setup, DiagnosticCode::Runtime))?;
        let object_indices = prepared.map_or_else(
            || object_indices(scene),
            |prepared| Arc::clone(&prepared.indices),
        );
        for component in scene.objects.iter().flat_map(|object| &object.components) {
            if let Component::Script {
                binding,
                source_kind: Some(_),
                ..
            } = &component.kind
            {
                return Err(diag(
                    DiagnosticCode::InvalidAuthoring,
                    Phase::Setup,
                    &format!(
                        "Lua asset {} requires a project snapshot",
                        binding.source_id
                    ),
                ));
            }
        }
        let draw_plan = match prepared {
            Some(prepared) => Arc::clone(&prepared.draw_plan),
            None => component_draw_plan(scene, &hierarchy, &object_indices, revision)?,
        };
        let draw_plan = grounded_plan(draw_plan, scene, &hierarchy, &start.meshes);
        for camera in draw_plan.chase_cameras() {
            camera
                .view
                .validate_look_actions(&scene.actions, &camera.id)
                .map_err(|error| {
                    diag(
                        DiagnosticCode::InvalidAuthoring,
                        Phase::Setup,
                        &error.to_string(),
                    )
                })?;
        }

        let (animations, mut animator_states, animated_objects) = self.resolve_animators(
            (&start.meshes, &start.clips),
            scene,
            &hierarchy,
            &object_indices,
            0..scene.objects.len(),
        )?;
        let animations = Arc::new(animations);
        let two_bone_ik = TwoBoneIkRuntime::new(scene, &hierarchy, &object_indices);

        let mut scripts = Vec::new();
        let mut has_state_scripts = false;
        for (owner_index, object) in scene.objects.iter().enumerate() {
            let owner_active = hierarchy.effectively_enabled[owner_index];
            for component in &object.components {
                if !component.enabled {
                    continue;
                }
                match &component.kind {
                    Component::Script {
                        binding, movement, ..
                    } if binding.enabled
                        && (owner_active
                            || scene.script_files.contains_key(&binding.source_id)
                            || scene.sources.get(&binding.source_id).is_some_and(|source| {
                                lua_component::legacy_file_source(&binding.source_id, source)
                            })) =>
                    {
                        let has_object_input = match &binding.target {
                            BindingTarget::Object(id) | BindingTarget::Group(id) => {
                                if animated_objects.contains(&owner_index) {
                                    return Err(diag(
                                        DiagnosticCode::InvalidAuthoring,
                                        Phase::Setup,
                                        &format!(
                                            "behavior {} and an imported animation both write the transform of {id}; disable one of them",
                                            component.id
                                        ),
                                    ));
                                }
                                true
                            }
                            BindingTarget::Application => false,
                        };
                        let is_state_script = !binding.state_defaults.is_empty()
                            || scene.sources.get(&binding.source_id).is_some_and(|s| {
                                matches!(
                                    s.host_api_version,
                                    STATE_HOST_API_VERSION
                                        | LIFECYCLE_HOST_API_VERSION
                                        | KINEMATIC_HOST_API_VERSION
                                )
                            });
                        has_state_scripts |= is_state_script;
                        scripts.push(ComponentScriptSlot {
                            active: hierarchy.effectively_enabled[owner_index],
                            component_id: component.id.clone(),
                            owner_index,
                            owner_id: object.id.clone(),
                            has_object_input,
                            movement: *movement,
                        });
                    }
                    _ => {}
                }
            }
        }
        let colliders = collider_slots(scene, &hierarchy.effectively_enabled);
        scripts.sort_by(|left, right| left.component_id.cmp(&right.component_id));

        let authoring = prepared.map_or_else(
            || Arc::new(scene.authoring_snapshot(&hierarchy)),
            |prepared| Arc::clone(&prepared.authoring),
        );
        let mut local_transforms = prepared.map_or_else(
            || {
                Arc::new(
                    scene
                        .objects
                        .iter()
                        .map(|object| object.transform.clone())
                        .collect(),
                )
            },
            |prepared| Arc::clone(&prepared.local),
        );
        let authored_transforms = if animations
            .iter()
            .any(ResolvedComponentAnimation::has_state_machine)
        {
            Arc::clone(&local_transforms)
        } else {
            Arc::default()
        };
        let mut pose_scratch = BlendedPoseScratch::default();
        if !animations.is_empty() {
            sample_initial_animations(
                &animations,
                &animator_states,
                &authored_transforms,
                Arc::make_mut(&mut local_transforms).as_mut_slice(),
            )?;
        }
        let prepared_pose = prepared.filter(|_| animations.is_empty());
        let (mut world_matrices, mut world_rotations) = match prepared_pose {
            Some(prepared) => (Arc::clone(&prepared.world), Arc::clone(&prepared.rotations)),
            None => world_transforms(scene, &hierarchy, &local_transforms)?,
        };
        validate_component_colliders(
            scene,
            &colliders,
            &local_transforms,
            &world_matrices,
            &world_rotations,
            &hierarchy.parents,
            Phase::Setup,
        )?;
        let draw_frame = match prepared_pose {
            // One prepared ahead does not know the ground a road lies on.
            Some(prepared) if !draw_plan.follows_ground() => prepared.draw_frame.clone(),
            _ => initial_draw_frame(scene, &draw_plan, &world_matrices, &world_rotations)?,
        };
        let colliders = Arc::new(colliders);

        let kinematic_owner =
            kinematic_owner_component(scene, &hierarchy, &object_indices, &animated_objects)
                .map_err(|message| {
                    diag(DiagnosticCode::InvalidAuthoring, Phase::Setup, &message)
                })?;

        let has_sound_binding = scripts
            .iter()
            .any(|slot| audio::has_sound_cue(&authoring.bindings[&slot.component_id].properties));
        let audio_requests = has_sound_binding.then(audio::CueRequests::default);
        let audio_emitters = if has_sound_binding {
            let has_listener = draw_frame
                .audio()
                .is_some_and(|frame| frame.listener.is_some());
            let emitters = audio::emitters_component(
                &scripts,
                &authoring,
                has_listener || draw_plan.has_transform_camera(),
            )?;
            (!emitters.is_empty()).then(|| Arc::new(emitters))
        } else {
            None
        };

        let command_schema = lifecycle::catalog_identity(&authoring)?;
        let commit_revision_required = authoring.bindings.values().any(|binding| {
            binding.enabled
                && authoring
                    .sources
                    .get(&binding.source_id)
                    .is_some_and(|source| source.host_api_version == LIFECYCLE_HOST_API_VERSION)
        });
        let defaults = RuntimeState::defaults(&authoring)?;
        let mut state = defaults.clone();

        let mut modules: Vec<Option<Module>> = std::iter::repeat_with(|| None)
            .take(scripts.len())
            .collect();
        let mut lookup = None;
        let scene_arc = prepared.map_or_else(
            || Arc::new(scene.clone()),
            |prepared| Arc::clone(&prepared.scene),
        );
        let particles = ParticleRuntime::new(&scene_arc, &hierarchy);
        let sprites = SpriteRuntime::new(&scene_arc, &hierarchy);
        let mut topology = TopologyEdits::default();
        let mut events_bus = None;
        let mut coroutines_sched = None;
        let mut host_per_slot = None;
        let script_calls = ScriptCalls::new(scripts.len());
        let mut reset_writes = None;
        let mut startup_transforms_changed = false;
        let mut reset_cues = Vec::new();
        let mut reset_logs = Vec::new();
        let mut cursor = CursorSettings::default();
        let mut input_bindings = Arc::new(scene_flow.seed_settings(authoring.actions.clone()));
        let mut binding_command = None;
        let reset_anim_states = Arc::new(animator_states.clone());
        // Scenes open beside this one join it as a script's
        // `host.load_additive` would add them, so their scripts can run.
        let opens_parts = scene.brings_scenes();
        if !scripts.is_empty() || opens_parts {
            let input = Rc::new(
                ValidatedActionFrame::neutral(&authoring.actions)
                    .map_err(|error| {
                        diag(
                            DiagnosticCode::InvalidInput,
                            Phase::Setup,
                            &error.to_string(),
                        )
                    })?
                    .with_devices(Arc::clone(&input_bindings), gamepad_connected)
                    .with_input_device(scene_flow.input_device()),
            );
            self.begin()?;
            self.begin_debug(0, 0, 0, 0, true);
            for slot in &scripts {
                let binding = &authoring.bindings[&slot.component_id];
                if slot.active
                    && authoring
                        .sources
                        .get(&binding.source_id)
                        .is_some_and(|source| source.host_api_version == LIFECYCLE_HOST_API_VERSION)
                {
                    let patch = self.evaluate_lifecycle(
                        &slot.component_id,
                        binding,
                        &authoring,
                        &defaults,
                        lifecycle::Invocation::Initialize,
                    )?;
                    RuntimeState::apply(&mut state, &slot.component_id, patch).map_err(
                        |error| {
                            error.context(
                                &slot.component_id,
                                binding,
                                authoring.sources.get(&binding.source_id),
                            )
                        },
                    )?;
                }
            }
            state.validate_total()?;
            let mut trial_state = state.clone();
            let audio_cues = audio_requests.as_ref().map(audio::CueRequests::trial);
            let mut trial_transforms: Option<Vec<Transform>> = None;
            let mut start_transforms = None;
            let is_file_based = scripts.iter().any(|slot| {
                let binding = &authoring.bindings[&slot.component_id];
                if scene.script_files.contains_key(&binding.source_id) {
                    return true;
                }
                authoring
                    .sources
                    .get(&binding.source_id)
                    .is_some_and(|source| {
                        lua_component::legacy_file_source(&binding.source_id, source)
                    })
            });
            lookup = (is_file_based || opens_parts).then(|| {
                let mut protected = kinematic_owner.as_ref().map_or_else(HashMap::new, |owner| {
                    owner.protected_component_transforms(
                        &authoring,
                        &object_indices,
                        &hierarchy,
                        &colliders,
                    )
                });
                protected.extend(
                    animated_objects
                        .iter()
                        .map(|&index| (index, "an Animator controls this Transform".into())),
                );
                protected.extend(
                    two_bone_ik
                        .protected()
                        .map(|(index, why)| (index, why.into())),
                );
                protected.extend(super::physics::vehicle::wheel_protections(
                    scene, &hierarchy,
                ));
                let slots_meta: Arc<Vec<SlotMeta>> = Arc::new(
                    scripts
                        .iter()
                        .map(|slot| {
                            let binding = &authoring.bindings[&slot.component_id];
                            SlotMeta {
                                component_id: slot.component_id.clone(),
                                source_id: binding.source_id.clone(),
                                owner_id: slot.owner_id.clone(),
                                properties: Arc::new(binding.properties.clone()),
                            }
                        })
                        .collect(),
                );
                let shared = &scene_arc;
                let session = Rc::new(
                    ObjectSession::new(Arc::clone(shared), Arc::clone(&hierarchy))
                        .with_meshes(Arc::clone(&start.meshes))
                        .with_assets(scene_flow.assets.for_session()),
                );
                Rc::new(ObjectLookup::new(
                    session,
                    Arc::clone(shared),
                    &hierarchy,
                    Arc::clone(&object_indices),
                    protected,
                    slots_meta,
                ))
            });
            if lookup.is_some() {
                events_bus = Some(Rc::new(RefCell::new(EventBus::default())));
                coroutines_sched = Some(Rc::new(RefCell::new(CoroutineScheduler::new(
                    scripts.len(),
                ))));
                host_per_slot = Some(Rc::new(
                    scripts
                        .iter()
                        .map(|slot| {
                            let binding = &authoring.bindings[&slot.component_id];
                            let kinematic = slot.movement == ScriptMovement::KinematicSphere;
                            let has_sound = audio::has_sound_cue(&binding.properties);
                            // Provide host table up-front so on_start emit reaches any module.
                            Some(self.lua_host_table(kinematic, has_sound).clone())
                        })
                        .collect(),
                ));
            }
            let queries = self.query_invocation_component(
                || ComponentQueryInput {
                    colliders: Arc::clone(&colliders),
                    local: Arc::clone(&local_transforms),
                    world: Arc::clone(&world_matrices),
                    rotations: Arc::clone(&world_rotations),
                    hierarchy: Arc::clone(&hierarchy),
                },
                lookup.is_some(),
                &authoring,
                0,
                revision,
                kinematic_owner.as_ref(),
            )?;
            let initial_overrides = Arc::default();
            let callback = lookup.as_ref().map(|lookup| {
                CurrentCallback::new(
                    &self.lua,
                    CallbackContext {
                        capture: self.script_capture().cloned(),
                        input: Rc::clone(&input),
                        lookup,
                        transforms: &local_transforms,
                        world_matrices: &world_matrices,
                        world_rotations: &world_rotations,
                        visual_overrides: &initial_overrides,
                        animations: &animations,
                        animator_states: Arc::clone(&reset_anim_states),
                        physics: None,
                        layer_overrides: None,
                        fixed_dt: self.limits.fixed_dt * scene_flow.scale(),
                        fixed_frame: 0,
                        scene: scene_flow.snapshot(scene_flow.time(), self.limits.fixed_dt),
                        queries: queries
                            .as_ref()
                            .expect("component callbacks can run queries"),
                        // Kept sources read as they left the last scene.
                        audio_sources: scene_flow
                            .arrival
                            .as_ref()
                            .map_or_else(Arc::default, |arrival| Arc::clone(&arrival.audio)),
                        beat_clock: scene_flow
                            .arrival
                            .as_ref()
                            .and_then(|arrival| arrival.beat.clock),
                        playing_particles: particles.playing(),
                        ribbon_states: particles.ribbon_states(),
                        sprite_states: sprites.states(),
                        two_bone_ik_weights: Arc::default(),
                        look_at: Arc::default(),
                        loose: Arc::default(),
                        blackboards: Arc::default(),
                        target_groups: Arc::default(),
                        nav: Arc::default(),
                        nav_queries: crate::navigation::NavQueries::not_ready(),
                        noise_room: Default::default(),
                        timelines: Arc::default(),
                        audio: audio_cues.as_ref().map(|trial| trial.context(&authoring)),
                        events: events_bus.as_ref().map(Rc::clone),
                        coroutines: coroutines_sched.as_ref().map(Rc::clone),
                        host_per_slot: host_per_slot.as_ref().map(Rc::clone),
                        calls: Some(Rc::clone(&script_calls)),
                        batch_state: None,
                        batch_slots: None,
                        chase_cameras: None,
                    },
                )
            });
            for (index, slot) in scripts.iter().enumerate() {
                if let Some(callback) = &callback {
                    callback.set_active_slot(index);
                }
                let mut module = None;
                let output = self.evaluate_component_binding(
                    slot,
                    &authoring,
                    &scene.script_files,
                    &local_transforms,
                    &object_indices,
                    0.0,
                    &input,
                    queries.as_deref(),
                    audio_cues.as_ref().map(audio::CueTrial::requests),
                    &state,
                    Some((&mut module, lookup.as_ref().map(|lookup| &lookup.session))),
                )?;
                script_calls.publish(index, module.as_ref());
                if let Some(module) = module {
                    callback
                        .as_ref()
                        .expect("file callback snapshot")
                        .flush_transform_writes(
                            &local_transforms,
                            &mut start_transforms,
                            slot.owner_index,
                            output.transform,
                        );
                    modules[index] = Some(module);
                } else if let Some(transform) = output.transform {
                    if !same_transform(&local_transforms[slot.owner_index], &transform) {
                        trial_transforms.get_or_insert_with(|| local_transforms.as_ref().clone())
                            [slot.owner_index] = transform;
                    }
                }
                RuntimeState::apply(&mut trial_state, &slot.component_id, output.state).map_err(
                    |error| {
                        let binding = &authoring.bindings[&slot.component_id];
                        error.context(
                            &slot.component_id,
                            binding,
                            authoring.sources.get(&binding.source_id),
                        )
                    },
                )?;
            }
            if let Some(callback) = callback {
                run_lifecycle_changes(
                    self,
                    &callback,
                    &hierarchy,
                    &object_indices,
                    false,
                    &scripts,
                    &mut modules,
                    &local_transforms,
                    &mut start_transforms,
                    &authoring,
                    0,
                )?;
                scene_flow.commit(callback.take_scene_writes());
                // Startup is tick 0: a load `on_start` asks for counts it.
                scene_flow.end_load_tick();
                reset_writes = callback.finish_writes(&local_transforms, &mut start_transforms);
                topology = callback.take_topology();
                if let (true, Some(lookup)) = (opens_parts, &lookup) {
                    lookup
                        .session
                        .load_open_parts(scene, &mut topology)
                        .map_err(|message| {
                            diag(DiagnosticCode::InvalidAuthoring, Phase::Setup, &message)
                        })?;
                }
                reset_logs = callback.take_logs();
                callback.cursor_writes().apply(&mut cursor);
                binding_command = callback.take_binding_command();
                scene_flow.commit_saved_bindings(binding_command.as_ref(), None);
                if binding_command == Some(BindingCommand::Reset) {
                    input_bindings = Arc::new(input_bindings.reset());
                }
            }
            reset_cues = audio_cues.map_or_else(Vec::new, audio::CueTrial::take);
            reset_cues.retain(|cue| cue.position.is_some());
            drop(queries);
            if let Some(trial) = trial_transforms {
                let mut trial_world = Vec::with_capacity(trial.len());
                let mut trial_rot = Vec::with_capacity(trial.len());
                scene
                    .resolve_world_matrices_into(&hierarchy, &trial, &mut trial_world)
                    .map_err(|error| {
                        diag(
                            DiagnosticCode::InvalidOutput,
                            Phase::Commit,
                            &error.to_string(),
                        )
                    })?;
                scene.resolve_world_rotations_into(&hierarchy, &trial, &mut trial_rot);
                validate_component_colliders(
                    scene,
                    &colliders,
                    &trial,
                    &trial_world,
                    &trial_rot,
                    &hierarchy.parents,
                    Phase::Commit,
                )?;
                draw_plan
                    .build_frame(scene, &trial_world, &trial_rot)
                    .map_err(|error| {
                        diag(
                            DiagnosticCode::InvalidOutput,
                            Phase::Commit,
                            &error.to_string(),
                        )
                    })?;
            }
            // Nothing is drawn yet: a call here is a plain start.
            if let Some(writes) = &mut reset_writes {
                for (id, request) in std::mem::take(&mut writes.animators_from_pose) {
                    let row = animations.iter().position(|a| a.component_id == id);
                    if row.is_none() {
                        // The start switches it on.
                        let request = FromPoseRequest {
                            seconds: 0.0,
                            ..request
                        };
                        writes.animators_from_pose.insert(id, request);
                    } else if let (Some(animator_index), Some(state_index)) = (row, request.state) {
                        writes.animator_writes.push(animator::AnimatorWrite::Play {
                            animator_index,
                            state_index,
                            crossfade: 0.0,
                        });
                    }
                }
            }
            if let Some(writes) = reset_writes
                .as_ref()
                .filter(|w| !w.animator_writes.is_empty())
            {
                let mut dirty = vec![(false, false); animations.len()];
                for write in &writes.animator_writes {
                    let idx = write.animator_index();
                    let (p, played) = animator::apply_animator_write(
                        &animations[idx],
                        &mut animator_states[idx],
                        write,
                    );
                    dirty[idx].0 |= p;
                    dirty[idx].1 |= played;
                }
                let transforms =
                    start_transforms.get_or_insert_with(|| local_transforms.as_ref().clone());
                for (idx, (params_dirty, explicit_play)) in dirty.into_iter().enumerate() {
                    if !params_dirty && !explicit_play {
                        continue;
                    }
                    if let ResolvedAnimatorMode::StateMachine(sm) = &animations[idx].mode {
                        if params_dirty && !explicit_play {
                            animator::evaluate_transitions(sm, &mut animator_states[idx]);
                        }
                        animator::sample_state_machine(
                            sm,
                            &animator_states[idx],
                            &authored_transforms,
                            &mut pose_scratch,
                            transforms,
                        )
                        .map_err(|error| {
                            diag(
                                DiagnosticCode::InvalidOutput,
                                Phase::Commit,
                                &error.to_string(),
                            )
                        })?;
                    }
                }
            }
            trial_state.validate_total()?;
            if let Some(start_transforms) = start_transforms {
                startup_transforms_changed = true;
                local_transforms = Arc::new(start_transforms);
                scene
                    .resolve_world_matrices_into(
                        &hierarchy,
                        &local_transforms,
                        Arc::make_mut(&mut world_matrices),
                    )
                    .map_err(|error| {
                        diag(
                            DiagnosticCode::InvalidOutput,
                            Phase::Commit,
                            &error.to_string(),
                        )
                    })?;
                scene.resolve_world_rotations_into(
                    &hierarchy,
                    &local_transforms,
                    Arc::make_mut(&mut world_rotations),
                );
                validate_component_colliders(
                    scene,
                    &colliders,
                    &local_transforms,
                    &world_matrices,
                    &world_rotations,
                    &hierarchy.parents,
                    Phase::Commit,
                )?;
            }
        }

        let (visual_overrides, _) = if let Some(lookup) = &lookup {
            build_trial_overrides(
                &RuntimeVisualOverrides::default(),
                reset_writes.as_ref(),
                Some(lookup),
            )
        } else {
            (RuntimeVisualOverrides::default(), false)
        };
        let scene_with_enabled = scene_with_write_toggles(scene, reset_writes.as_ref());

        self.check_cancelled()?;
        let animation_starts = if animations
            .iter()
            .any(|animation| animation.button.is_some())
        {
            vec![None; animations.len()]
        } else {
            Vec::new()
        };
        let redraw =
            startup_transforms_changed || visual_overrides != RuntimeVisualOverrides::default();
        let visual_overrides = Arc::new(visual_overrides);
        // Startup either commits as a whole or ends Play.
        script_calls.take_ran();
        let built_modules = lookup.and_then(|lookup| {
            Modules::new(
                self,
                modules,
                host_per_slot.unwrap_or_default(),
                &scripts,
                lookup,
                events_bus.unwrap_or_default(),
                coroutines_sched.unwrap_or_default(),
                script_calls,
            )
        });
        let nav_agents = built_modules.as_ref().map_or_else(
            || NavAgentSlot::collect(scene),
            |modules| Arc::clone(&modules.borrow().lookup.nav_agents),
        );
        let mut ai = AiRuntime::new(scene, &nav_agents);
        if let Some(writes) = reset_writes.as_ref() {
            ai.trees.apply(&writes.blackboard);
            ai.trees.wait_noises(&writes.noises);
        }
        let camera_switch = reset_writes
            .as_ref()
            .and_then(|writes| writes.cameras.switch.as_ref());
        let camera_presentation = CameraPresentation::stage(&draw_frame, camera_switch, false);
        let source_audio = super::source_audio::SourceRuntime::arriving(
            scene_flow
                .arrival
                .as_ref()
                .map(|arrival| (&arrival.audio, &arrival.beat)),
            &self.sound_beats,
        );
        let staged_globals = globals
            .stage()
            .map_err(|error| self.error(error, Phase::Commit, DiagnosticCode::InvalidOutput))?;
        let mut runtime = Runtime {
            draw_frame,
            authoring,
            tick: 0,
            commit_revision: 0,
            last_step_commit_revision: None,
            physics_debug_epoch: 0,
            physics_debug: None,
            last_hud_activation: 0,
            pending_hud_action: None,
            commit_revision_required,
            command_schema,
            query_observations: Vec::new(),
            audio_batch: None,
            scene_flow,
            ui_session: Default::default(),
            ui_effect: Default::default(),
            source_audio,
            has_sound_binding,
            positional_emitters: None,
            kinematic_owner,
            animations: Arc::default(),
            animation_starts,
            state,
            script_logs: reset_logs,
            cursor,
            input_bindings,
            binding_command,
            control_sets: Default::default(),
            interactions: Default::default(),
            touches: Default::default(),
            rumble_command: None,
            gamepad_connected,
            component_world: Some(ComponentWorld {
                scene: scene_arc,
                hierarchy,
                object_indices,
                local_transforms,
                visual_overrides,
                world_matrices,
                world_rotations,
                scripts,
                has_state_scripts,
                modules: built_modules,
                lifecycle_pending: false,
                animations,
                animator_states,
                authored_transforms,
                pose_scratch: RefCell::new(pose_scratch),
                colliders,
                collision_meshes: start.meshes,
                clips: start.clips,
                physics: None,
                layer_overrides: stage_layer_overrides(scene, None, reset_writes.as_ref()),
                draw_plan,
                particles,
                sprites,
                nav: NavRuntime {
                    pending: reset_writes
                        .as_ref()
                        .map(|writes| writes.nav_commands.clone())
                        .unwrap_or_default(),
                    area_states: reset_writes
                        .as_ref()
                        .map(|writes| {
                            let mut states = crate::navigation::AreaStates::new();
                            crate::navigation::apply_area_commands(
                                &mut states,
                                &writes.nav_area_commands,
                            );
                            Arc::new(states)
                        })
                        .unwrap_or_default(),
                    ..NavRuntime::default()
                },
                ai,
                nav_agents,
                timeline: TimelineRuntime::default(),
                net_sync: NetSyncRuntime::default(),
                kept_below: Default::default(),
                met_others: false,
                predict: Default::default(),
                two_bone_ik,
                loose: Default::default(),
                air: Default::default(),
                audio_emitters,
                audio_requests,
                spare_local: ScratchPool::default(),
                spare_world: ScratchPool::default(),
                spare_rotations: ScratchPool::default(),
                shakes: Default::default(),
                culling: Default::default(),
                camera_area: Default::default(),
                path_warnings: Default::default(),
                target_groups: Default::default(),
                parts: component_parts::WorldParts::holding(start.held),
            }),
        };
        {
            let world = runtime
                .component_world
                .as_mut()
                .expect("Reset constructed component world");
            world.timeline = TimelineRuntime::new(&world.scene);
            world.net_sync = NetSyncRuntime::new(&world.scene);
            world.target_groups = super::target_group::TargetGroups::new(&world.scene);
            let mut staged = None;
            if let Some(writes) = reset_writes.as_ref() {
                world.target_groups.commit(&writes.target_groups);
                staged = world.start_loose(writes);
            }
            if !world.two_bone_ik.is_empty() {
                let physics = world.physics.as_ref().map(|physics| physics.borrow());
                let solved = world.two_bone_ik.step(
                    &PoseTick {
                        committed: &world.local_transforms,
                        parents: &world.hierarchy.parents,
                        weights: reset_writes
                            .as_ref()
                            .map(|writes| &writes.two_bone_ik_weights),
                        looks: reset_writes.as_ref().map(|writes| &writes.look_at),
                        physics: physics.as_deref(),
                        dt: 0.0,
                        ease: &|_| 1.0,
                    },
                    |owner| world.hierarchy.effectively_enabled[owner],
                    &mut staged,
                );
                drop(physics);
                world.two_bone_ik.commit(solved);
            }
            if let Some(mut local) = staged {
                world.keep_placed_loose(&mut local);
                let (next_world, next_rot, next_draw) = world.resolve_staged_transforms(
                    &world.scene,
                    &world.hierarchy,
                    &world.colliders,
                    &world.draw_plan,
                    &local,
                    &world.visual_overrides,
                )?;
                world.local_transforms = Arc::new(local);
                world.world_matrices = Arc::new(next_world);
                world.world_rotations = Arc::new(next_rot);
                runtime.draw_frame = next_draw;
            }
            runtime.scene_flow.net.set_synced(world.net_sync.ids());
            let spawnable = world.scene.runtime_prefabs.keys().cloned().collect();
            runtime.scene_flow.net.set_spawnable(spawnable);
            if let Some(writes) = reset_writes.as_ref() {
                world.timeline.pending = writes.timeline_commands.clone();
            }
            self.start_world_parts(world, &runtime.draw_frame, &mut topology);
            if !topology.is_empty() || scene_with_enabled.is_some() {
                let module_set = world
                    .modules
                    .as_ref()
                    .expect("topology requires Lua modules")
                    .clone();
                let mut modules = module_set.borrow_mut();
                if let Some(due) = world.parts.due() {
                    due.put_back(&mut topology, &modules.lookup.session, world);
                }
                let changes = (topology, scene_with_enabled);
                let build =
                    |engine: &mut Self, (topology, enabled): (_, Option<ComponentScene>)| {
                        let rebuilt = world.rebuild_population(
                            engine,
                            topology,
                            enabled.map(Cow::Owned),
                            &world.local_transforms,
                            &world.visual_overrides,
                            &runtime.authoring,
                            &modules.lookup.session,
                            &modules.lookup.slots,
                            revision,
                            reset_writes
                                .as_ref()
                                .map_or(&EMPTY_FROM_POSE, |writes| &writes.animators_from_pose),
                            Vec::new,
                        )?;
                        if let (Some(population), Some(_)) = (&rebuilt, world.parts.due()) {
                            // A part whose bodies cannot be made is left out too.
                            let layers = CollisionLayers {
                                settings: runtime.scene_flow.physics_settings(),
                                overrides: world.layer_overrides.as_deref(),
                            };
                            world.rebuild_physics(
                                population,
                                engine.limits.fixed_dt,
                                false,
                                layers,
                            )?;
                        }
                        Ok(rebuilt)
                    };
                let (rebuilt, refused) =
                    component_parts::with_parts_that_fit(self, changes, build)?;
                if let Some(due) = world.parts.due() {
                    due.refuse(refused);
                }
                if let Some(rebuilt) = rebuilt {
                    self.check_cancelled()?;
                    if let Some(spawned) = &rebuilt.spawned_scripts {
                        runtime.state = spawned.prepare_state(self, &runtime.state)?;
                        runtime.authoring = Arc::clone(&spawned.authoring);
                    }
                    runtime.kinematic_owner = rebuilt.kinematic_owner.clone();
                    runtime.draw_frame = rebuilt.install(
                        world,
                        Some(&mut modules),
                        self,
                        &mut runtime.animation_starts,
                    );
                }
            } else if prepared.is_none() || redraw {
                // Ensure draw_frame reflects start_transforms or visual_overrides if modified during on_start.
                runtime.draw_frame = world
                    .draw_plan
                    .build_frame_with_overrides(
                        &world.scene,
                        &world.hierarchy,
                        &world.world_matrices,
                        &world.world_rotations,
                        &world.visual_overrides,
                    )
                    .map_err(invalid_commit)?;
            }
            let due = world.parts.due().cloned();
            let made_ready: Vec<_> = due.iter().flat_map(|due| due.cooked()).collect();
            if let Some(physics) = PhysicsState::rebuild_preserving_velocities(
                None,
                &world.scene,
                &world.hierarchy,
                &world.local_transforms,
                &world.world_matrices,
                &world.world_rotations,
                &world.colliders,
                &world.collision_meshes,
                self.limits.fixed_dt,
                !world.scripts.is_empty(),
                CollisionLayers {
                    settings: runtime.scene_flow.physics_settings(),
                    overrides: world.layer_overrides.as_deref(),
                },
                &made_ready,
            )? {
                let mut physics = physics;
                if let Some(arrival) = runtime.scene_flow.arrival.as_ref() {
                    physics.set_component_velocities(&arrival.velocities);
                }
                let physics_rc = Rc::new(RefCell::new(physics));
                if let Some(writes) = reset_writes.as_ref() {
                    let mut phys_mut = physics_rc.borrow_mut();
                    world.sync_loose(&mut phys_mut, 0.0);
                    if !writes.character_moves.is_empty() {
                        phys_mut
                            .commit_character_moves(&writes.character_moves, self.limits.fixed_dt);
                    }
                    phys_mut.apply_lua_writes(&writes.rigid_bodies);
                    phys_mut.apply_joint_motor_writes(&writes.joint_motors);
                    phys_mut.apply_joint_restores(&writes.joint_restores);
                    phys_mut.request_breaks(&writes.breaks);
                    phys_mut.apply_force_volume_writes(&writes.force_volumes);
                    phys_mut.apply_vehicle_inputs(&writes.vehicle_inputs);
                    for (id, seconds) in &writes.drops {
                        phys_mut.drop_through(id, *seconds);
                    }
                }
                world.physics = Some(physics_rc);
            }
            let look = LookInput {
                frame: None,
                writes: reset_writes.as_ref().map(|writes| &writes.cameras.looks),
            };
            // Groups stand at their members' centre before anything reads them.
            world.place_target_groups(&mut runtime.draw_frame)?;
            // The first test after a load or Reset shows the area's camera
            // at once.
            world
                .update_camera_area(&mut runtime.draw_frame, true)
                .map_err(invalid_commit)?;
            world.publish_chase_cameras(&mut runtime.draw_frame, None, 0.0, Some(look));
            if let Some(presentation) = camera_presentation {
                presentation.commit(&mut runtime.draw_frame, world, camera_switch);
            }
            let layered_scene = Arc::clone(&world.scene);
            world.sprites.set_layers(
                runtime.scene_flow.physics_settings().sorting_layers(),
                &layered_scene,
                &world.hierarchy,
            );
            world.publish_object_layers(
                &mut runtime.draw_frame,
                runtime.scene_flow.physics_settings(),
            );
            world.publish_particles(
                &mut runtime.draw_frame,
                &mut runtime.script_logs,
                0.0,
                runtime.scene_flow.time(),
                runtime.scene_flow.wind_now(),
                reset_writes
                    .as_ref()
                    .map_or(&[], |writes| writes.particles.as_slice()),
                reset_writes
                    .as_ref()
                    .map_or(&[], |writes| writes.sprites.as_slice()),
                &[],
            );
            runtime
                .draw_frame
                .set_shader_time(runtime.scene_flow.time() as f32);
            world.publish_fade(&mut runtime.draw_frame);
            runtime.publish_ui_text();
            runtime.scene_flow.publish_post(&mut runtime.draw_frame);
        }
        // A kept source whose clip this scene lacks stops, with a warning.
        let mut commands = Vec::new();
        for id in runtime
            .source_audio
            .stop_missing(&self.sound_durations, &mut commands)
        {
            let name = runtime
                .component_scene()
                .and_then(|scene| {
                    scene
                        .objects
                        .iter()
                        .find(|object| object.components.iter().any(|c| c.id == id))
                })
                .map_or_else(|| id.clone(), |object| object.name.clone());
            runtime.script_logs.push(crate::ScriptLog {
                binding_id: String::new(),
                object_id: String::new(),
                level: crate::ScriptLogLevel::Warning,
                message: format!(
                    "Kept object \"{name}\" stopped its sound: the clip is missing here."
                ),
                location: None,
            });
        }
        commands.extend(
            runtime.source_audio.commit(
                runtime.draw_frame.audio().map(AsRef::as_ref),
                &self.sound_durations,
                0.0,
                reset_writes
                    .as_ref()
                    .map_or(&[], |writes| writes.audio.as_slice()),
                runtime.scene_flow.mixer(),
                runtime.scene_flow.mixer().paused
                    || runtime.ui_session.paused
                    || runtime.scene_flow.scale() == 0.0,
            ),
        );
        runtime
            .source_audio
            .publish_motion(&mut runtime.draw_frame, 0.0, None);
        if !(commands.is_empty() && reset_cues.is_empty()) {
            runtime.audio_batch = Some(super::AudioBatch {
                tick: 0,
                commit_revision: 0,
                commands,
                cues: reset_cues,
            });
        }
        if let Some(writes) = &reset_writes {
            writes.ui_controls.commit(&mut runtime, 0);
        }
        globals.commit(staged_globals);
        self.settle_assets(&mut runtime);
        self.settle_world_parts(&mut runtime);
        Ok(runtime)
    }

    pub(super) fn step_component_with_input(
        &mut self,
        runtime: &mut Runtime,
        input: &ActionFrame,
        mouse_position: Option<MousePosition>,
        devices: &InputDevices,
        ui_event: Option<&rot_scene::game_ui::UiInput>,
    ) -> Result<(), Diagnostic> {
        if ui_event.is_none() {
            self.plan_assets(runtime);
            self.plan_world_parts(runtime);
        }
        let calls = script_calls(runtime);
        let device = component_input_device::in_use(runtime, input, devices, ui_event.is_none());
        let result =
            self.step_component_pass(runtime, input, mouse_position, devices, device, ui_event);
        settle_calls(runtime, calls, result.is_err());
        if result.is_ok() {
            self.settle_assets(runtime);
            self.settle_world_parts(runtime);
            runtime.scene_flow.set_input_device(device);
            // A switch or a rebinding shows in the frame it was made in.
            runtime.publish_ui_text();
            self.collect_carried(runtime);
        }
        result
    }

    fn step_component_pass(
        &mut self,
        runtime: &mut Runtime,
        input: &ActionFrame,
        mouse_position: Option<MousePosition>,
        devices: &InputDevices,
        device: rot_scene::input::InputDevice,
        ui_event: Option<&rot_scene::game_ui::UiInput>,
    ) -> Result<(), Diagnostic> {
        use crate::system_profile::System;
        // While a profile capture runs, the tick and each system's span are
        // recorded; otherwise each span is one check.
        let _tick = self.tick_span();
        let span = self.system_span(System::Input);
        let advance = ui_event.is_none();
        let unscaled_dt = self.limits.fixed_dt;
        let dt = runtime.time_scale() * unscaled_dt;
        let simulate = advance && dt > 0.0;
        let previous_chase = runtime.draw_frame.chase_camera_samples().cloned();
        let chase_dt = if simulate { unscaled_dt } else { 0.0 };
        let elapsed = if advance { dt } else { 0.0 };
        // The beat clock goes with the mixer: by unscaled time, held while
        // sound is paused. Staged, so a tick that fails leaves it.
        let mut beat = runtime.source_audio.beat.clone();
        let beats = if simulate && !runtime.scene_flow.mixer().paused && !runtime.ui_session.paused
        {
            beat.tick(unscaled_dt)
        } else {
            Vec::new()
        };
        let time = runtime.scene_flow.time() + elapsed;
        if !time.is_finite() {
            return Err(diag(
                DiagnosticCode::TickExhausted,
                Phase::Setup,
                "Scaled simulation clock overflowed.",
            ));
        }
        let world = runtime
            .component_world
            .as_ref()
            .expect("component world checked by caller");
        let binding_view = devices.binding_change.as_ref().map_or_else(
            || Arc::clone(&runtime.input_bindings),
            |change| Arc::clone(&change.bindings),
        );
        let mut control_sets = runtime.control_sets.clone();
        let mut interactions = runtime.interactions.clone();
        let actions = runtime.input_bindings.actions();
        let mut taken = input
            .validate_against(actions)
            .map_err(|error| {
                diag(
                    DiagnosticCode::InvalidInput,
                    Phase::Setup,
                    &error.to_string(),
                )
            })?
            .with_mouse_position(mouse_position)
            .with_mouse_motion(devices.mouse_motion)
            .with_game_screen(devices.game_screen)
            .with_safe_area(devices.safe_area)
            .with_devices(Arc::clone(&binding_view), devices.gamepad_connected)
            .with_input_device(device);
        // Processors shape the recorded values once, before control sets.
        taken.apply_processors(actions);
        let mut touches = runtime.touches.clone();
        if advance {
            let given = touches.admit(taken.touches());
            taken = taken.with_touches(given);
        }
        let validated = Rc::new(interactions.step(
            control_sets.filter(taken, actions),
            actions,
            unscaled_dt,
            advance,
        ));
        drop(span);
        let next = runtime.tick.checked_add(1).ok_or_else(|| {
            diag(
                DiagnosticCode::TickExhausted,
                Phase::Setup,
                "runtime tick exhausted; reset before continuing",
            )
        })?;
        let commit_revision = runtime.commit_revision.checked_add(1).ok_or_else(|| {
            diag(
                DiagnosticCode::CommitExhausted,
                Phase::Setup,
                "commit revision exhausted; Reset before continuing",
            )
        })?;
        let debug_epoch = runtime.physics_debug_epoch;
        // Net Sync costs nothing until a session has peers or events.
        let net_active = (!world.net_sync.is_empty() || runtime.scene_flow.net.spawns())
            && !runtime.scene_flow.net.is_idle();
        if world.is_static() && advance && !net_active && world.parts.due().is_none() {
            runtime.scene_flow.net.consume_unheard();
            let world_mut = runtime
                .component_world
                .as_mut()
                .expect("component world checked above");
            let areas = world_mut.draw_plan.has_camera_areas();
            let presentation = (previous_chase.is_some() || areas)
                .then(|| CameraPresentation::stage(&runtime.draw_frame, None, areas))
                .flatten();
            let area_switch = world_mut
                .update_camera_area(&mut runtime.draw_frame, true)
                .map_err(invalid_commit)?;
            world_mut.publish_chase_cameras(
                &mut runtime.draw_frame,
                previous_chase.as_ref(),
                chase_dt,
                Some(LookInput {
                    frame: Some(&validated),
                    writes: None,
                }),
            );
            if let Some(presentation) = presentation {
                presentation.commit(&mut runtime.draw_frame, world_mut, area_switch.as_ref());
            }
            // Cleared first, so a particle warning from this tick reaches
            // the Console.
            runtime.script_logs.clear();
            runtime.script_logs = component_commands::unheard(&validated, self.commands_enabled);
            runtime.script_logs.extend(world_mut.path_warnings.take());
            world_mut.publish_object_layers(
                &mut runtime.draw_frame,
                runtime.scene_flow.physics_settings(),
            );
            let span = self.system_span(System::Particles);
            world_mut.publish_particles(
                &mut runtime.draw_frame,
                &mut runtime.script_logs,
                dt,
                runtime.scene_flow.time(),
                runtime.scene_flow.wind_now(),
                &[],
                &[],
                &[],
            );
            drop(span);
            world_mut.publish_shakes(
                &mut runtime.draw_frame,
                &[],
                next,
                runtime.scene_flow.time(),
                runtime.scene_flow.shake_scale(),
            );
            runtime
                .draw_frame
                .set_shader_time(runtime.scene_flow.time() as f32);
            world_mut.publish_fade(&mut runtime.draw_frame);
            component_input_device::publish_language(
                &runtime.scene_flow,
                &mut runtime.draw_frame,
                &mut runtime.source_audio,
            );
            runtime.scene_flow.publish_post(&mut runtime.draw_frame);
            let physics = world_mut.physics.as_ref().map(|physics| physics.borrow());
            runtime.source_audio.publish_motion(
                &mut runtime.draw_frame,
                if simulate { dt } else { 0.0 },
                Some(world_mut.sound_walls(physics.as_deref())),
            );
            drop(physics);
            runtime.source_audio.beat = beat;
            runtime.audio_batch = None;
            runtime.query_observations.clear();
            runtime.tick = next;
            runtime.scene_flow.advance(dt);
            // A load whose scripts are all gone still finishes.
            runtime.scene_flow.end_load_tick();
            runtime.commit_revision = commit_revision;
            runtime.last_step_commit_revision = Some(commit_revision);
            if debug_epoch != 0 && simulate {
                runtime.publish_physics_debug(Vec::new(), false);
            }
            return Ok(());
        }
        if simulate
            && world.physics.as_ref().is_some_and(|p| {
                let physics = p.borrow();
                physics.has_simulation()
                    && !physics.has_driven()
                    && !physics.breaks_due(runtime.scene_flow.time())
            })
            && world.scripts.is_empty()
            && world.animations.is_empty()
            && world.timeline.is_empty()
            && world.ai.is_empty()
            && world.two_bone_ik.is_empty()
            && !net_active
            && world.parts.due().is_none()
        {
            self.check_cancelled()?;
            runtime.scene_flow.net.consume_unheard();
            runtime.audio_batch = None;
            runtime.query_observations.clear();
            runtime.script_logs = component_commands::unheard(&validated, self.commands_enabled);
            let world_mut = runtime
                .component_world
                .as_mut()
                .expect("component world checked above");
            let areas = world_mut.draw_plan.has_camera_areas();
            let presentation = (previous_chase.is_some() || areas)
                .then(|| CameraPresentation::stage(&runtime.draw_frame, None, areas))
                .flatten();
            let span = self.system_span(System::Physics);
            // What is left of a session can still be on its way out of the
            // world after it.
            let mut lost = Vec::new();
            let (moved, staged_local) = {
                let mut physics = world_mut
                    .physics
                    .as_ref()
                    .expect("physics checked above")
                    .borrow_mut();
                let water_time = runtime.scene_flow.time() as f32;
                physics.apply_water(&world_mut.scene, &world_mut.world_matrices, water_time);
                physics.apply_force_volumes(
                    &world_mut.scene,
                    &world_mut.hierarchy,
                    &world_mut.world_matrices,
                    &world_mut.world_rotations,
                    dt,
                );
                if physics.feels_wind() {
                    let wind = runtime.scene_flow.wind_now();
                    let field = world_mut.air.field(
                        &world_mut.scene,
                        &world_mut.hierarchy.parents,
                        &world_mut.visual_overrides,
                        &world_mut.world_matrices,
                        (wind, water_time),
                    );
                    physics.apply_wind(&field);
                }
                physics.update_vehicles(dt);
                physics.step(dt);
                let mut staged_local: Option<Vec<Transform>> = None;
                let mut moved = physics.write_back_transforms(
                    &world_mut.hierarchy,
                    &world_mut.world_matrices,
                    &world_mut.world_rotations,
                    &world_mut.local_transforms,
                    &mut staged_local,
                    |committed| world_mut.spare_local.clone_from(committed),
                    world_mut.met_others.then_some(&mut lost),
                )?;
                if physics.has_vehicles() {
                    moved |= physics.pose_wheels(
                        &world_mut.scene,
                        &world_mut.world_matrices,
                        &world_mut.local_transforms,
                        &mut staged_local,
                        |committed| world_mut.spare_local.clone_from(committed),
                    )?;
                }
                (moved, staged_local)
            };
            if moved {
                let mut next_local = staged_local.expect("moved guarantees staged_local");
                let ((next_world, next_rot, next_draw), _) = world_mut.resolve_after_physics(
                    &mut next_local,
                    || world_mut.placed(None, None, &world_mut.predict),
                    &mut lost,
                )?;
                runtime.draw_frame = next_draw;
                let prev_local =
                    std::mem::replace(&mut world_mut.local_transforms, Arc::new(next_local));
                if let Ok(vec) = Arc::try_unwrap(prev_local) {
                    world_mut.spare_local.put(vec);
                }
                let prev_world =
                    std::mem::replace(&mut world_mut.world_matrices, Arc::new(next_world));
                if let Ok(vec) = Arc::try_unwrap(prev_world) {
                    world_mut.spare_world.put(vec);
                }
                let prev_rot =
                    std::mem::replace(&mut world_mut.world_rotations, Arc::new(next_rot));
                if let Ok(vec) = Arc::try_unwrap(prev_rot) {
                    world_mut.spare_rotations.put(vec);
                }
            }
            world_mut.halt_lost(&lost);
            drop(span);
            world_mut.place_target_groups(&mut runtime.draw_frame)?;
            let area_switch = world_mut
                .update_camera_area(&mut runtime.draw_frame, true)
                .map_err(invalid_commit)?;
            world_mut.publish_chase_cameras(
                &mut runtime.draw_frame,
                previous_chase.as_ref(),
                chase_dt,
                Some(LookInput {
                    frame: Some(&validated),
                    writes: None,
                }),
            );
            if let Some(presentation) = presentation {
                presentation.commit(&mut runtime.draw_frame, world_mut, area_switch.as_ref());
            }
            world_mut.publish_object_layers(
                &mut runtime.draw_frame,
                runtime.scene_flow.physics_settings(),
            );
            let span = self.system_span(System::Particles);
            world_mut.publish_particles(
                &mut runtime.draw_frame,
                &mut runtime.script_logs,
                dt,
                runtime.scene_flow.time(),
                runtime.scene_flow.wind_now(),
                &[],
                &[],
                &[],
            );
            drop(span);
            world_mut.publish_shakes(
                &mut runtime.draw_frame,
                &[],
                next,
                runtime.scene_flow.time(),
                runtime.scene_flow.shake_scale(),
            );
            runtime
                .draw_frame
                .set_shader_time(runtime.scene_flow.time() as f32);
            world_mut.publish_fade(&mut runtime.draw_frame);
            component_input_device::publish_language(
                &runtime.scene_flow,
                &mut runtime.draw_frame,
                &mut runtime.source_audio,
            );
            runtime.scene_flow.publish_post(&mut runtime.draw_frame);
            let physics = world_mut.physics.as_ref().map(|physics| physics.borrow());
            runtime.source_audio.publish_motion(
                &mut runtime.draw_frame,
                dt,
                Some(world_mut.sound_walls(physics.as_deref())),
            );
            drop(physics);
            runtime.source_audio.beat = beat;
            runtime.tick = next;
            runtime.scene_flow.advance(dt);
            runtime.scene_flow.end_load_tick();
            runtime.commit_revision = commit_revision;
            runtime.last_step_commit_revision = Some(commit_revision);
            if debug_epoch != 0 && simulate {
                runtime.publish_physics_debug(Vec::new(), false);
            }
            return Ok(());
        }

        let module_set = world.modules.clone();
        let mut modules = module_set.as_ref().map(|modules| modules.borrow_mut());
        if let Some(modules) = &modules {
            modules.validate(self, runtime.tick)?;
            if modules.max_attempt > runtime.tick {
                let index = modules
                    .instances
                    .iter()
                    .position(|opt| {
                        opt.as_ref()
                            .is_some_and(|module| module.last_attempt > runtime.tick)
                    })
                    .unwrap_or(0);
                let slot = &world.scripts[index];
                let binding = &runtime.authoring.bindings[&slot.component_id];
                return Err(diag(
                    DiagnosticCode::Runtime,
                    Phase::Setup,
                    "A previous tick was discarded after Lua ran. Restart Play or replace the affected script before continuing.",
                )
                .context(
                    &slot.component_id,
                    binding,
                    runtime.authoring.sources.get(&binding.source_id),
                ));
            }
            modules.events.borrow_mut().begin_tick();
        }

        self.begin()?;
        self.begin_debug(
            runtime.tick,
            next,
            runtime.commit_revision,
            commit_revision,
            false,
        );
        let queries = self.query_invocation_component(
            || world.query_snapshot(),
            modules.is_some(),
            &runtime.authoring,
            runtime.tick,
            runtime.draw_frame.scene().revision,
            runtime.kinematic_owner.as_ref(),
        )?;
        let span = self.system_span(System::Timeline);
        let mut staged_transforms: Option<Vec<Transform>> = None;
        // Timelines pose their targets first; animators and scripts may then
        // move the same objects.
        let (mut timeline_events, mut timeline_writes) = (Vec::new(), TimelineWrites::default());
        let ribbon_states = world.particles.ribbon_states();
        let staged_timeline = world.timeline.step(
            &world.scene,
            &world.object_indices,
            &world.local_transforms,
            &world.animations,
            if simulate { dt } else { 0.0 },
            |owner| {
                world
                    .visual_overrides
                    .object_enabled
                    .get(&owner)
                    .copied()
                    .unwrap_or(world.hierarchy.effectively_enabled[owner])
            },
            &mut staged_transforms,
            simulate,
            &mut timeline_events,
            &mut timeline_writes,
            &super::timeline_property::Present {
                overrides: &world.visual_overrides,
                audio: &runtime.source_audio.states,
                sprites: world.sprites.states().as_deref(),
                ribbons: ribbon_states.as_deref(),
                nav: &world.nav.states,
                areas: &world.nav.area_states,
                weights: world.two_bone_ik.weights(),
                timelines: None,
            },
        );
        // Timed Rect Transform changes advance on game time, as Timeline
        // tracks do, before scripts run.
        if simulate {
            ui_tween::step(
                world.visual_overrides.ui.iter(),
                dt as f32,
                &mut timeline_writes.properties.ui,
            );
        }
        drop(span);
        let span = self.system_span(System::Animators);
        let mut staged_animator_states =
            (!world.animations.is_empty()).then(|| world.animator_states.clone());
        let mut single_clip_times = if world.animations.is_empty() {
            Vec::new()
        } else {
            vec![None; world.animations.len()]
        };
        // Objects the session's host does not send this game are off here.
        let mut net_hidden = runtime.scene_flow.net.hidden(world, advance);
        let mut staged_state = if world.has_state_scripts {
            Some(runtime.state.clone())
        } else {
            None
        };
        let mut pressed = Vec::new();
        let mut animation_events = Vec::new();
        let mut root_moves = Vec::new();
        // Markers of Animators whose speed another game set.
        let mut lent_events = 0;
        // Net Sync's Sync Animator: Animators another game owns take its
        // updates and follow it, before every Animator steps.
        let mut staged_anim_follow = staged_animator_states
            .as_mut()
            .filter(|_| advance && net_active)
            .filter(|_| {
                world
                    .net_sync
                    .syncs_animators(&world.scene, &world.object_indices)
            })
            .map(|states| {
                let view = runtime.scene_flow.net.view();
                world.net_sync.follow_animators(
                    &NetSyncTick {
                        view: &view,
                        now: next,
                        fixed_dt: unscaled_dt,
                        scene: &world.scene,
                        indices: &world.object_indices,
                        committed: &world.local_transforms,
                        below: &|| world.below(),
                    },
                    &world.animations,
                    states,
                    |owner| world.hierarchy.effectively_enabled[owner],
                )
            });
        let follows = |index: usize| {
            staged_anim_follow
                .as_ref()
                .is_some_and(|follow| follow.followers[index])
        };
        let mut staged_loose = world.staged_loose();
        if let Some(loose) = staged_loose.as_mut().filter(|_| simulate) {
            loose.advance(dt);
            loose.before_sample(
                None,
                staged_transforms.get_or_insert_with(|| world.local_transforms.as_ref().clone()),
            );
        }
        if let Some(anim_states) = staged_animator_states.as_mut().filter(|_| simulate) {
            let mut scratch = world.pose_scratch.borrow_mut();
            for (index, animation) in world.animations.iter().enumerate() {
                if net_hidden.as_ref().is_some_and(|hidden| {
                    let owner = world.object_indices.get(&animation.object_id);
                    owner.is_some_and(|&owner| hidden.covers(owner, &world.hierarchy.parents))
                }) {
                    continue;
                }
                match &animation.mode {
                    ResolvedAnimatorMode::SingleClip {
                        clip,
                        resolved_tracks,
                        looping,
                    } => {
                        let st = &mut anim_states[index];
                        let before = st.state_time;
                        if let Some(action) = &animation.button {
                            if matches!(validated.get(action), Some(ActionValue::Button(state)) if state.pressed)
                            {
                                pressed.push(index);
                                st.state_time = 0.0;
                            } else if runtime.animation_starts[index].is_some() {
                                st.state_time += dt;
                            } else {
                                continue;
                            }
                        } else {
                            st.state_time += dt;
                        }
                        single_clip_times[index] = Some(st.state_time);
                        let transforms = staged_transforms
                            .get_or_insert_with(|| world.local_transforms.as_ref().clone());
                        st.step_from_pose(dt, transforms);
                        clip.apply_indexed(
                            resolved_tracks,
                            *looping,
                            st.state_time * st.playback_speed,
                            transforms,
                        )
                        .map_err(|error| {
                            diag(
                                DiagnosticCode::InvalidOutput,
                                Phase::Commit,
                                &error.to_string(),
                            )
                        })?;
                        animator::hold_single_clip_root(animation, st, transforms);
                        st.apply_from_pose(transforms);
                        if let Some(root) = animation
                            .root_motion
                            .as_ref()
                            .and_then(|root| root.single.as_ref())
                            .filter(|_| st.root_motion)
                        {
                            // A press restarts the clip, which moves nothing.
                            let cycles = st.playback_speed / f64::from(clip.duration());
                            let from = before.min(st.state_time) * cycles;
                            let delta = root.step(clip, from, st.state_time * cycles, *looping);
                            root_moves.push((index, root_motion::RootMove::new(delta)));
                        }
                    }
                    ResolvedAnimatorMode::StateMachine(sm) if follows(index) => {
                        let st = &mut anim_states[index];
                        if !st.started {
                            continue;
                        }
                        animator::step_following(
                            sm,
                            &animation.object_id,
                            st,
                            dt,
                            &mut animation_events,
                            &mut lent_events,
                        )
                        .map_err(|error| {
                            diag(
                                DiagnosticCode::InvalidOutput,
                                Phase::Update,
                                &error.to_string(),
                            )
                        })?;
                        let transforms = staged_transforms
                            .get_or_insert_with(|| world.local_transforms.as_ref().clone());
                        st.step_from_pose(dt, transforms);
                        animator::sample_state_machine(
                            sm,
                            st,
                            &world.authored_transforms,
                            &mut scratch,
                            transforms,
                        )
                        .map_err(|error| {
                            diag(
                                DiagnosticCode::InvalidOutput,
                                Phase::Commit,
                                &error.to_string(),
                            )
                        })?;
                        st.apply_from_pose(transforms);
                    }
                    ResolvedAnimatorMode::StateMachine(sm) => {
                        let st = &mut anim_states[index];
                        if animation.button.as_ref().is_some_and(|action| {
                            matches!(validated.get(action), Some(ActionValue::Button(state)) if state.pressed)
                        }) {
                            pressed.push(index);
                            st.started = true;
                            st.current_state = sm.entry_state;
                            st.state_time = 0.0;
                            st.layer_time = 0.0;
                            st.blend = None;
                        } else if st.started {
                            let delta = animator::step_state_machine(
                                sm, &animation.object_id, st, dt, &mut animation_events, &mut lent_events,
                            ).map_err(|error| {
                                diag(DiagnosticCode::InvalidOutput, Phase::Update, &error.to_string())
                            })?;
                            if animation.root_motion.is_some() && st.root_motion {
                                root_moves.push((index, delta));
                            }
                        } else {
                            continue;
                        }
                        let transforms = staged_transforms
                            .get_or_insert_with(|| world.local_transforms.as_ref().clone());
                        st.step_from_pose(dt, transforms);
                        animator::sample_state_machine(
                            sm,
                            st,
                            &world.authored_transforms,
                            &mut scratch,
                            transforms,
                        )
                        .map_err(|error| {
                            diag(
                                DiagnosticCode::InvalidOutput,
                                Phase::Commit,
                                &error.to_string(),
                            )
                        })?;
                        st.apply_from_pose(transforms);
                    }
                }
            }
            // A Timeline clip shows over what its Animator posed, which
            // stepped as usual underneath and carries on after the clip.
            // With Root Motion, the clip's root travel replaces the
            // Animator's own; an Animator following Net Sync shows the clip
            // and leaves travel to the game that owns it.
            for shown in &timeline_writes.clips {
                let animation = &world.animations[shown.animator];
                let Some(pose) = animation.timeline_clips.get(&shown.clip) else {
                    continue;
                };
                let transforms = staged_transforms
                    .get_or_insert_with(|| world.local_transforms.as_ref().clone());
                pose.apply(shown.seconds, transforms).map_err(|error| {
                    diag(
                        DiagnosticCode::InvalidOutput,
                        Phase::Commit,
                        &error.to_string(),
                    )
                })?;
                let Some((root, clip_root)) = animation
                    .root_motion
                    .as_ref()
                    .filter(|_| anim_states[shown.animator].root_motion)
                    .zip(pose.root.as_ref())
                else {
                    continue;
                };
                rot_scene::hold_in_place(&mut transforms[root.node], clip_root.start());
                if root.height {
                    rot_scene::hold_height(&mut transforms[root.node], clip_root.start_height());
                }
                if follows(shown.animator) {
                    continue;
                }
                root_moves.retain(|(index, _)| *index != shown.animator);
                if let Some(from) = shown.from {
                    root_moves.push((shown.animator, pose.root_travel(from, shown.seconds)));
                }
            }
        }
        if let Some(loose) = staged_loose.as_mut().filter(|_| simulate) {
            loose.after_sample(
                None,
                &world.local_transforms,
                staged_transforms.get_or_insert_with(|| world.local_transforms.as_ref().clone()),
                dt,
            );
        }
        // Root motion moves its targets after every Animator has posed.
        let mut root_writes = RootMotionWrites::default();
        if !root_moves.is_empty() {
            let physics = world.physics.as_ref().map(|physics| physics.borrow());
            let frames = root_motion::Frames {
                parents: &world.hierarchy.parents,
                committed: &world.local_transforms,
                world_matrices: &world.world_matrices,
                world_rotations: &world.world_rotations,
                physics: physics.as_deref(),
                dt,
            };
            for (index, delta) in root_moves {
                let root = world.animations[index]
                    .root_motion
                    .as_ref()
                    .expect("root moves come from Root Motion animators");
                // Shown again in this tick, it has no controller until the
                // tick ends.
                if !world.hierarchy.effectively_enabled[root.target] {
                    continue;
                }
                // A root bone physics has takes nobody along.
                if staged_loose
                    .as_ref()
                    .is_some_and(|loose| loose.holds(root.node))
                {
                    continue;
                }
                let moved = root_motion::apply(
                    root,
                    delta,
                    &frames,
                    &mut staged_transforms,
                    &mut root_writes,
                );
                // One that another game put near the end of the world, or
                // gave its speed, stops there.
                let lent = staged_animator_states
                    .as_ref()
                    .is_some_and(|states| states[index].lent);
                if !(moved.is_err() && (lent || world.was_placed(root.target))) {
                    moved?;
                }
            }
        }
        drop(span);
        let span = self.system_span(System::Events);
        let had_animation_writes = staged_transforms.is_some();
        let audio_cues = world.audio_requests.as_ref().map(audio::CueRequests::trial);
        let debugger_armed = self.debugger_armed.get();
        let use_batch = simulate
            && !debugger_armed
            && !world.lifecycle_pending
            && modules.as_ref().is_some_and(|modules| {
                modules.batch.is_some() && modules.pending_spawn_start.is_empty()
            });
        let callback_animator_states = staged_animator_states
            .as_ref()
            .map_or_else(Arc::default, |states| Arc::new(states.clone()));
        let globals = modules
            .as_ref()
            .map(|_| runtime.scene_flow.globals_transaction(&self.lua));
        let nav_queries = crate::navigation::NavQueries::for_world(world);
        let mut callback = modules.as_ref().map(|modules| {
            CurrentCallback::new(
                &self.lua,
                CallbackContext {
                    capture: self.script_capture().cloned(),
                    input: Rc::clone(&validated),
                    lookup: &modules.lookup,
                    transforms: &world.local_transforms,
                    world_matrices: &world.world_matrices,
                    world_rotations: &world.world_rotations,
                    visual_overrides: &world.visual_overrides,
                    animations: &world.animations,
                    animator_states: callback_animator_states,
                    physics: world.physics.clone(),
                    layer_overrides: world.layer_overrides.clone(),
                    fixed_dt: dt,
                    fixed_frame: if advance { next } else { runtime.tick },
                    scene: runtime.scene_flow.snapshot(time, unscaled_dt),
                    queries: queries
                        .as_ref()
                        .expect("component callbacks can run queries"),
                    audio_sources: Arc::clone(&runtime.source_audio.states),
                    beat_clock: beat.clock,
                    playing_particles: world.particles.playing(),
                    ribbon_states: world.particles.ribbon_states(),
                    sprite_states: world.sprites.states(),
                    two_bone_ik_weights: Arc::clone(world.two_bone_ik.weights()),
                    look_at: Arc::clone(world.two_bone_ik.looks()),
                    loose: Arc::clone(&world.loose),
                    blackboards: Arc::clone(world.ai.trees.boards()),
                    noise_room: world.ai.trees.noise_room(),
                    target_groups: Arc::clone(world.target_groups.members()),
                    nav: Arc::clone(&world.nav.states),
                    nav_queries: Rc::clone(&nav_queries),
                    timelines: Arc::clone(&world.timeline.states),
                    audio: audio_cues
                        .as_ref()
                        .map(|trial| trial.context(&runtime.authoring)),
                    events: Some(Rc::clone(&modules.events)),
                    coroutines: Some(Rc::clone(&modules.coroutines)),
                    host_per_slot: Some(Rc::clone(&modules.host_per_slot)),
                    calls: Some(Rc::clone(&modules.calls)),
                    batch_state: use_batch
                        .then(|| modules.batch.as_ref().expect("checked batch").state.clone()),
                    batch_slots: use_batch.then(|| {
                        Arc::clone(
                            &modules
                                .batch
                                .as_ref()
                                .expect("checked batch")
                                .slot_index_vec,
                        )
                    }),
                    chase_cameras: previous_chase.clone(),
                },
            )
        });
        if let Some(callback) = &callback {
            callback.begin_control_sets(control_sets.stage(runtime.input_bindings.actions()));
        }
        if let Some(callback) = &callback {
            callback.stage_writes(|writes| {
                let timeline =
                    timeline_writes.stage(writes, &world.scene, &world.hierarchy.parents);
                let hidden = net_hidden
                    .as_mut()
                    .is_some_and(|hidden| hidden.stage(&mut writes.object_enabled));
                root_writes.stage(writes) | timeline | hidden
            });
            callback.begin_net_hidden(net_hidden.take());
        }
        if let (Some(modules), Some(callback)) = (modules.as_deref_mut(), callback.as_ref()) {
            if !modules.pending_spawn_start.is_empty() {
                start_spawned_modules(
                    self,
                    modules,
                    callback,
                    &world.scripts,
                    &world.local_transforms,
                    &mut staged_transforms,
                    &runtime.authoring,
                    next,
                )?;
            }
        }
        // Typed commands run first, in the order they arrived.
        let mut had_command_writes = false;
        if let (true, Some(modules), Some(callback)) =
            (advance, modules.as_deref_mut(), callback.as_ref())
        {
            if !callback.snapshot().input.commands().is_empty() {
                had_command_writes = component_commands::dispatch(
                    self,
                    world,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                )?;
            }
        }
        let contact_events = if simulate && !world.scripts.is_empty() {
            world
                .physics
                .as_ref()
                .map_or_else(Vec::new, |p| p.borrow().pending_events().to_vec())
        } else {
            Vec::new()
        };
        if let (Some(change), Some(callback)) = (&devices.binding_change, callback.as_ref()) {
            if !simulate {
                if let Some(modules) = modules.as_deref_mut() {
                    component_ui::mark_event_attempt(modules, "binding_changed", next);
                }
            }
            callback
                .dispatch_binding_change(change)
                .map_err(|error| self.error(error, Phase::Update, DiagnosticCode::Runtime))?;
        }
        let mut peer_faults = component_net_stand::PeerFaults::default();
        if let (true, Some(modules), Some(callback)) =
            (advance, modules.as_deref_mut(), callback.as_ref())
        {
            peer_faults.begin(self);
            let mut teller = component_net_stand::Teller {
                engine: self,
                faults: &mut peer_faults,
                modules,
                attempt: next,
            };
            callback
                .dispatch_net(&mut teller)
                .map_err(|error| self.error(error, Phase::Update, DiagnosticCode::Runtime))?;
            peer_faults.finish(self);
        }
        // The player picked up the other device.
        let mut had_device_writes = false;
        if device != runtime.input_device() {
            if let (Some(modules), Some(callback)) = (modules.as_deref_mut(), callback.as_ref()) {
                had_device_writes = component_input_device::dispatch(
                    self,
                    device,
                    world,
                    &runtime.authoring,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                )?;
            }
        }
        // The beats this tick reached, in order.
        for beat in beats {
            if let (Some(modules), Some(callback)) = (modules.as_deref_mut(), callback.as_ref()) {
                had_device_writes |= component_beat::tell_scripts(
                    self,
                    world,
                    &runtime.authoring,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                    Module::handles_beat,
                    |module, pose| module.invoke_beat(self, pose, beat, next),
                )?;
            }
        }
        // The last tick changed the walkable ground.
        if let (true, Some(modules), Some(callback)) = (
            simulate && world.nav.changed,
            modules.as_deref_mut(),
            callback.as_ref(),
        ) {
            had_device_writes |= component_beat::tell_scripts(
                self,
                world,
                &runtime.authoring,
                modules,
                callback,
                next,
                &mut staged_transforms,
                Module::hears_nav_changed,
                |module, pose| module.invoke_nav_changed(self, pose, next),
            )?;
        }
        // What `host.save.restore` staged reaches its objects' scripts
        // first, after spawned scripts start.
        let mut had_load_writes = false;
        if let (true, Some(modules), Some(callback)) =
            (advance, modules.as_deref_mut(), callback.as_ref())
        {
            if !callback.snapshot().scene.pending_loads().is_empty() {
                had_load_writes = component_object_loads::dispatch(
                    self,
                    world,
                    &runtime.authoring,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                )?;
            }
        }
        // A save changed outside the game is told once, whoever read it.
        if let (true, Some(modules), Some(callback)) =
            (advance, modules.as_deref_mut(), callback.as_ref())
        {
            let edited = callback.snapshot().scene.untold_save_edits();
            if !edited.is_empty() {
                had_load_writes |= component_save_edits::dispatch(
                    self,
                    world,
                    modules,
                    callback,
                    next,
                    edited,
                    &mut staged_transforms,
                )?;
            }
        }
        // `host.net.send_to` messages reach the scripts on their object.
        let mut net_messages_dropped = 0;
        let mut had_net_message_writes = false;
        if let (true, Some(modules), Some(callback)) =
            (advance, modules.as_deref_mut(), callback.as_ref())
        {
            let view = callback.snapshot().scene.net().clone();
            if view
                .events
                .iter()
                .any(|event| matches!(event, crate::net::NetEvent::ObjectMessage { .. }))
            {
                (had_net_message_writes, net_messages_dropped) = component_net_messages::dispatch(
                    self,
                    &view,
                    world,
                    &runtime.authoring,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                    &mut peer_faults,
                )?;
            }
        }
        had_net_message_writes |= had_load_writes | had_command_writes | had_device_writes;
        if let (Some(event), Some(modules), Some(callback)) =
            (ui_event, modules.as_deref_mut(), callback.as_ref())
        {
            component_ui::invoke(
                self,
                event,
                world,
                &runtime.authoring,
                modules,
                callback,
                next,
                &mut staged_transforms,
            )?;
        }
        let mut had_contact_writes = false;
        if !contact_events.is_empty() {
            if let (Some(mods_mut), Some(cb)) = (modules.as_deref_mut(), callback.as_ref()) {
                for ev in &contact_events {
                    for &owner_idx in [ev.owner_a, ev.owner_b].iter() {
                        let other_idx = if owner_idx == ev.owner_a {
                            ev.owner_b
                        } else {
                            ev.owner_a
                        };
                        let other_id = &world.scene.objects[other_idx].id;
                        for (slot_idx, slot) in world.scripts.iter().enumerate() {
                            if !slot.active
                                || slot.owner_index != owner_idx
                                || !world.hierarchy.effectively_enabled[owner_idx]
                            {
                                continue;
                            }
                            if !mods_mut.instances[slot_idx]
                                .as_ref()
                                .is_some_and(|m| m.handles_contact_event(ev.kind))
                            {
                                continue;
                            }
                            if debugger_armed {
                                if let Some(session) = self.debugger.borrow_mut().as_mut() {
                                    let binding = &runtime.authoring.bindings[&slot.component_id];
                                    let source_hash = mods_mut.instances[slot_idx]
                                        .as_ref()
                                        .map(|m| m.source_hash.clone())
                                        .unwrap_or_default();
                                    session.context(super::debug::Context {
                                        source_id: binding.source_id.clone(),
                                        source_hash,
                                        binding_id: slot.component_id.clone(),
                                        object_id: Some(slot.owner_id.clone()),
                                        phase: Phase::Update,
                                    });
                                }
                            }
                            self.binding_count.set(0);
                            mods_mut.max_attempt = mods_mut.max_attempt.max(next);
                            let original = staged_transforms
                                .as_deref()
                                .unwrap_or(&world.local_transforms)[slot.owner_index]
                                .clone();
                            let result = {
                                let snapshot = cb.snapshot();
                                let _slot_guard =
                                    lua_component::push_slot_override(&snapshot, slot_idx);
                                mods_mut.instances[slot_idx]
                                    .as_mut()
                                    .expect("checked module")
                                    .invoke_contact_event(
                                        self,
                                        ev.kind,
                                        &original,
                                        other_id,
                                        ev.contact_for(owner_idx),
                                        next,
                                    )
                            };
                            if debugger_armed {
                                if let Some(session) = self.debugger.borrow_mut().as_mut() {
                                    session.clear();
                                }
                            }
                            let implicit = match result {
                                Ok(implicit) => implicit,
                                Err(error) => {
                                    let binding = &runtime.authoring.bindings[&slot.component_id];
                                    return Err(error.context(
                                        &slot.component_id,
                                        binding,
                                        runtime.authoring.sources.get(&binding.source_id),
                                    ));
                                }
                            };
                            let before_pending = cb.has_pending_transforms();
                            cb.flush_transform_writes(
                                &world.local_transforms,
                                &mut staged_transforms,
                                slot.owner_index,
                                implicit,
                            );
                            if staged_transforms.is_some() || before_pending {
                                had_contact_writes = true;
                            }
                        }
                    }
                }
            }
        }
        // Then what the last step broke.
        if simulate && !world.scripts.is_empty() {
            let joints = world.physics.as_ref().map_or_else(Vec::new, |physics| {
                physics.borrow().pending_joint_breaks().to_vec()
            });
            if let (false, Some(modules), Some(callback)) =
                (joints.is_empty(), modules.as_deref_mut(), callback.as_ref())
            {
                had_contact_writes |= component_breaks::Stage {
                    engine: self,
                    world,
                    authoring: &runtime.authoring,
                    callback,
                    attempt: next,
                }
                .joint_breaks(&joints, modules, &mut staged_transforms)?;
            }
        }
        let breaking = simulate
            && world
                .physics
                .as_ref()
                .is_some_and(|physics| physics.borrow().breaks_due(runtime.scene_flow.time()));
        let mut break_plan = crate::physics::breakable::BreakPlan::default();
        let mut break_warnings = Vec::new();
        if let (true, Some(modules), Some(callback)) =
            (breaking, modules.as_deref_mut(), callback.as_ref())
        {
            let (plan, moved) = component_breaks::step(
                &component_breaks::Stage {
                    engine: self,
                    world,
                    authoring: &runtime.authoring,
                    callback,
                    attempt: next,
                },
                modules,
                &mut staged_transforms,
                runtime.scene_flow.time(),
                &mut break_warnings,
            )?;
            break_plan = plan;
            had_contact_writes |= moved;
        }
        // Particle hits from the last tick follow contacts, in the order the
        // systems logged them.
        let mut had_particle_hit_writes = false;
        if simulate {
            let hits = world.particles.hit_log().hits();
            if let (false, Some(modules), Some(callback)) =
                (hits.is_empty(), modules.as_deref_mut(), callback.as_ref())
            {
                had_particle_hit_writes = component_particle_hits::dispatch(
                    self,
                    hits,
                    world,
                    &runtime.authoring,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                )?;
            }
        }
        // Timeline events follow the Animators', on the Timeline's object.
        for (owner, name, value) in &timeline_events {
            animation_events.push(animator::AnimationEvent::named(
                &world.scene.objects[*owner].id,
                name,
                value.as_ref(),
            ));
        }
        let mut had_animation_event_writes = false;
        if !animation_events.is_empty() {
            if let (Some(modules), Some(callback)) = (modules.as_deref_mut(), callback.as_ref()) {
                had_animation_event_writes = component_animation_events::dispatch(
                    self,
                    &animation_events,
                    world,
                    &runtime.authoring,
                    modules,
                    callback,
                    next,
                    &mut staged_transforms,
                )?;
            }
        }
        drop(span);
        let span = self.system_span(System::Scripts);
        if use_batch {
            let batch = modules
                .as_ref()
                .and_then(|modules| modules.batch.as_ref())
                .expect("checked batch");
            if had_animation_writes
                || had_contact_writes
                || had_animation_event_writes
                || had_net_message_writes
                || had_particle_hit_writes
            {
                batch.resync_poses.set(true);
            }
            batch.sync_poses(
                self,
                staged_transforms
                    .as_deref()
                    .unwrap_or(&world.local_transforms),
            )?;
        }
        let mut force_resync = had_animation_writes
            || had_contact_writes
            || had_particle_hit_writes
            || had_animation_event_writes
            || had_net_message_writes
            || !simulate && staged_transforms.is_some();
        let mut batch_ran_upto: usize = 0;
        if use_batch {
            let mods_ref = modules.as_deref().expect("checked modules");
            let batch = mods_ref.batch.as_ref().expect("checked batch");
            self.binding_count.set(0);
            let packed_res = {
                let _batch_guard = self.enter_batch(&batch.state);
                batch.run(self, dt)
            };
            let failure_code = self.failure.get();
            if packed_res.is_err() || failure_code.is_some() {
                let cursor = batch.state.raw_get::<usize>(1i64).unwrap_or(0);
                let ran = cursor.clamp(1, batch.slot_index_vec.len());
                let failing_slot = cursor
                    .checked_sub(1)
                    .and_then(|idx| batch.slot_index_vec.get(idx).copied())
                    .unwrap_or(0);
                batch.resync_poses.set(true);
                let err = match packed_res {
                    Err(e) => self.error(e, Phase::Update, DiagnosticCode::Runtime),
                    Ok(_) => Diagnostic::plain(
                        failure_code.expect("checked failure_code"),
                        Phase::Update,
                        "behavior instruction budget or cancellation triggered",
                    ),
                };
                drop(callback.take());
                mark_batch_slots_attempted(&mut modules, ran, Some(failing_slot), next);
                let slot = &world.scripts[failing_slot];
                let binding = &runtime.authoring.bindings[&slot.component_id];
                return Err(err.context(
                    &slot.component_id,
                    binding,
                    runtime.authoring.sources.get(&binding.source_id),
                ));
            }
            batch_ran_upto = batch.slot_index_vec.len();
            // Keep resync enabled until the entire tick commits without subsequent writes.
            batch.resync_poses.set(true);
            let () = packed_res.expect("checked Ok");
            let explicit_log = callback
                .as_ref()
                .expect("file callback snapshot")
                .take_explicit_transform_log();
            if explicit_log.is_empty() {
                if let Err((failing_slot, err)) = batch.collect_dirty_direct(
                    self,
                    &world.local_transforms,
                    &mut staged_transforms,
                    |committed| world.spare_local.clone_from(committed),
                ) {
                    drop(callback.take());
                    mark_batch_slots_attempted(
                        &mut modules,
                        batch_ran_upto,
                        Some(failing_slot),
                        next,
                    );
                    let slot = &world.scripts[failing_slot];
                    let binding = &runtime.authoring.bindings[&slot.component_id];
                    return Err(err.context(
                        &slot.component_id,
                        binding,
                        runtime.authoring.sources.get(&binding.source_id),
                    ));
                }
            } else {
                force_resync = true;
                let mut dirty_implicit = Vec::new();
                let collect_res = {
                    let base_transforms = staged_transforms
                        .as_deref()
                        .unwrap_or(&world.local_transforms);
                    batch.collect_dirty(self, base_transforms, &mut dirty_implicit)
                };
                if let Err((failing_slot, err)) = collect_res {
                    drop(callback.take());
                    mark_batch_slots_attempted(
                        &mut modules,
                        batch_ran_upto,
                        Some(failing_slot),
                        next,
                    );
                    let slot = &world.scripts[failing_slot];
                    let binding = &runtime.authoring.bindings[&slot.component_id];
                    return Err(err.context(
                        &slot.component_id,
                        binding,
                        runtime.authoring.sources.get(&binding.source_id),
                    ));
                }
                if dirty_implicit.is_empty() {
                    for (_, owner_idx, pose) in explicit_log {
                        stage_transform_write(
                            &world.local_transforms,
                            &mut staged_transforms,
                            owner_idx,
                            pose,
                        );
                    }
                } else {
                    let mut merged: Vec<(usize, u8, usize, usize, Transform)> =
                        Vec::with_capacity(explicit_log.len() + dirty_implicit.len());
                    for (seq, (cursor, owner_idx, pose)) in explicit_log.into_iter().enumerate() {
                        merged.push((cursor, 0, seq, owner_idx, pose));
                    }
                    for (cursor, owner_idx, pose) in dirty_implicit {
                        merged.push((cursor, 1, 0, owner_idx, pose));
                    }
                    merged.sort_by_key(|entry| (entry.0, entry.1, entry.2));
                    for (_, _, _, owner_idx, pose) in merged {
                        stage_transform_write(
                            &world.local_transforms,
                            &mut staged_transforms,
                            owner_idx,
                            pose,
                        );
                    }
                }
            }
        } else if simulate {
            for (index, slot) in world.scripts.iter().enumerate() {
                if !slot.active
                    || (world.lifecycle_pending
                        && !world.hierarchy.effectively_enabled[slot.owner_index])
                {
                    continue;
                }
                if modules
                    .as_ref()
                    .and_then(|modules| modules.instances[index].as_ref())
                    .is_some()
                {
                    let cb = callback.as_ref().expect("file callback snapshot");
                    cb.set_active_slot(index);
                    self.binding_count.set(0);
                    let source_hash = modules
                        .as_ref()
                        .and_then(|m| m.instances[index].as_ref())
                        .map(|m| m.source_hash.clone())
                        .unwrap_or_default();
                    if debugger_armed {
                        if let Some(session) = self.debugger.borrow_mut().as_mut() {
                            let binding = &runtime.authoring.bindings[&slot.component_id];
                            session.context(super::debug::Context {
                                source_id: binding.source_id.clone(),
                                source_hash,
                                binding_id: slot.component_id.clone(),
                                object_id: Some(slot.owner_id.clone()),
                                phase: Phase::Update,
                            });
                        }
                    }
                    let original = &world.local_transforms[slot.owner_index];
                    let result = {
                        let mods_mut = modules.as_deref_mut().expect("checked modules");
                        mods_mut.max_attempt = mods_mut.max_attempt.max(next);
                        mods_mut.instances[index]
                            .as_mut()
                            .expect("checked instance")
                            .update_fast(self, original, dt, next)
                    };
                    if debugger_armed {
                        if let Some(session) = self.debugger.borrow_mut().as_mut() {
                            session.clear();
                        }
                    }
                    let implicit = match result {
                        Ok(implicit) => implicit,
                        Err(error) => {
                            let binding = &runtime.authoring.bindings[&slot.component_id];
                            return Err(error.context(
                                &slot.component_id,
                                binding,
                                runtime.authoring.sources.get(&binding.source_id),
                            ));
                        }
                    };
                    if slot.movement == ScriptMovement::KinematicSphere {
                        if let Some(output) = &implicit {
                            queries
                                .as_ref()
                                .expect("kinematic snapshot")
                                .validate_kinematic_output(&slot.component_id, original, output)
                                .map_err(|message| {
                                    let binding = &runtime.authoring.bindings[&slot.component_id];
                                    diag(DiagnosticCode::InvalidOutput, Phase::Output, &message)
                                        .context(
                                            &slot.component_id,
                                            binding,
                                            runtime.authoring.sources.get(&binding.source_id),
                                        )
                                })?;
                        }
                    }
                    cb.flush_transform_writes(
                        &world.local_transforms,
                        &mut staged_transforms,
                        slot.owner_index,
                        implicit,
                    );
                } else {
                    let output = self.evaluate_component_binding(
                        slot,
                        &runtime.authoring,
                        &world.scene.script_files,
                        &world.local_transforms,
                        &world.object_indices,
                        dt,
                        &validated,
                        queries.as_deref(),
                        audio_cues.as_ref().map(audio::CueTrial::requests),
                        &runtime.state,
                        None,
                    )?;
                    if let Some(transform) = output.transform {
                        if !same_transform(&world.local_transforms[slot.owner_index], &transform) {
                            staged_transforms
                                .get_or_insert_with(|| world.local_transforms.as_ref().clone())
                                [slot.owner_index] = transform;
                        }
                    }
                    if !output.state.is_empty() {
                        let state_mut = staged_state.get_or_insert_with(|| runtime.state.clone());
                        RuntimeState::apply(state_mut, &slot.component_id, output.state).map_err(
                            |error| {
                                let binding = &runtime.authoring.bindings[&slot.component_id];
                                error.context(
                                    &slot.component_id,
                                    binding,
                                    runtime.authoring.sources.get(&binding.source_id),
                                )
                            },
                        )?;
                    }
                }
            }
        }
        drop(span);
        let span = self.system_span(System::Coroutines);
        if let (Some(modules_ref), Some(cb)) =
            (modules.as_mut().filter(|_| advance), callback.as_ref())
        {
            let mut resumed = Vec::new();
            let result = CoroutineScheduler::step(
                &modules_ref.coroutines,
                self,
                &cb.snapshot(),
                &mut resumed,
                &modules_ref.lookup.slots,
                &runtime.authoring,
                &mut peer_faults,
            );
            for index in resumed {
                if let Some(module) = &mut modules_ref.instances[index] {
                    module.last_attempt = next;
                    modules_ref.max_attempt = modules_ref.max_attempt.max(next);
                }
            }
            if let Err(err) = result {
                drop(callback.take());
                if use_batch {
                    mark_batch_slots_attempted(&mut modules, batch_ran_upto, None, next);
                }
                return Err(err);
            }
        }
        drop(span);
        let mut staged_predict = None;
        if let (true, Some(modules), Some(callback)) =
            (simulate, modules.as_deref(), callback.as_ref())
        {
            let view = if self.predicts.get() {
                runtime.scene_flow.net.view()
            } else {
                Default::default()
            };
            let pass = component_predict::PredictPass {
                world,
                authoring: &runtime.authoring,
                input: &validated,
                actions: runtime.input_bindings.actions(),
                now: next,
                dt,
                fixed_dt: unscaled_dt,
                net: &view.state,
                events: &view.events,
                debugger_armed,
            };
            staged_predict =
                Some(self.run_predictions(callback, modules, &mut staged_transforms, &pass));
        }
        let staged_predict = match staged_predict.transpose() {
            Ok(stage) => stage.flatten(),
            Err(err) => {
                drop(callback.take());
                if use_batch {
                    mark_batch_slots_attempted(&mut modules, batch_ran_upto, None, next);
                }
                return Err(err);
            }
        };
        // A batched script keeps its own copy of the pose.
        force_resync |= staged_predict.as_ref().is_some_and(|stage| stage.moved);
        let span = self.system_span(System::LateUpdate);
        if let (Some(modules_ref), Some(cb)) = (
            modules.as_deref_mut().filter(|_| simulate),
            callback.as_ref(),
        ) {
            let pass = component_late_update::LatePass {
                world,
                authoring: &runtime.authoring,
                queries: queries.as_deref(),
                dt,
                next,
                debugger_armed,
            };
            match self.run_late_updates(cb, modules_ref, &mut staged_transforms, pass) {
                Ok(moved) => force_resync |= moved,
                Err(err) => {
                    drop(callback.take());
                    if use_batch {
                        mark_batch_slots_attempted(&mut modules, batch_ran_upto, None, next);
                    }
                    return Err(err);
                }
            }
        }
        drop(span);
        if let (Some(modules), Some(cb)) = (modules.as_deref_mut(), callback.as_ref()) {
            if let Some(due) = world.parts.due() {
                cb.change_topology(|topology| due.queue(topology));
            }
            let result = run_lifecycle_changes(
                self,
                cb,
                &world.hierarchy,
                &world.object_indices,
                world.lifecycle_pending,
                &world.scripts,
                &mut modules.instances,
                &world.local_transforms,
                &mut staged_transforms,
                &runtime.authoring,
                next,
            );
            if result.is_err() {
                modules.max_attempt = modules.max_attempt.max(next);
            }
            result?;
        }
        // Trees with Script Tasks or Script Checks stage now, while their
        // functions can run; other scenes stage after the writes, as before.
        let mut flushed_for_trees = false;
        let early_ai = match callback.as_ref() {
            Some(cb) if simulate && world.ai.has_script_nodes() => {
                let span = self.system_span(System::Ai);
                flushed_for_trees =
                    cb.flush_pending_transforms(&world.local_transforms, &mut staged_transforms);
                let (board_writes, noises, toggles) = cb.tree_inputs();
                let abort = RefCell::new(None);
                let run =
                    |call: crate::behavior_tree::ScriptCall<'_>| self.tree_script(cb, call, &abort);
                let stage = component_tree_scripts::stage_ai(
                    world,
                    time,
                    next,
                    staged_transforms.as_deref(),
                    component_tree_scripts::controller_enabled(world, Some(&toggles)),
                    &nav_queries,
                    (&board_writes, &noises),
                    Some(&run),
                );
                drop(span);
                if let Some(error) = abort.into_inner() {
                    if let Some(modules) = modules.as_deref_mut() {
                        modules.max_attempt = modules.max_attempt.max(next);
                    }
                    return Err(error);
                }
                Some(stage)
            }
            _ => None,
        };
        let (
            writes,
            topology,
            script_logs,
            has_external_xform,
            cursor,
            binding_command,
            control_stage,
            rumble,
            scene_writes,
        ) = if let Some(cb) = callback {
            net_hidden = cb.take_net_hidden();
            let has_external_xform = flushed_for_trees || cb.has_pending_transforms();
            let writes = cb.finish_writes(&world.local_transforms, &mut staged_transforms);
            let topology = cb.take_topology();
            let logs = cb.take_logs();
            (
                writes,
                topology,
                logs,
                has_external_xform,
                cb.cursor_writes(),
                cb.take_binding_command(),
                cb.take_control_sets(),
                cb.take_rumble(),
                cb.take_scene_writes(),
            )
        } else {
            let mut topology = TopologyEdits::default();
            if breaking {
                break_plan = component_breaks::step_unheard(
                    world,
                    &mut topology,
                    runtime.scene_flow.time(),
                    &mut break_warnings,
                );
            }
            (
                {
                    let mut staged = timeline_writes.staged(&world.scene, &world.hierarchy.parents);
                    if !root_writes.is_empty() {
                        root_writes.stage(staged.get_or_insert_with(Default::default));
                    }
                    if let Some(hidden) = &mut net_hidden {
                        let writes = staged.get_or_insert_with(Default::default);
                        hidden.stage(&mut writes.object_enabled);
                    }
                    staged
                },
                topology,
                component_commands::unheard(&validated, self.commands_enabled),
                false,
                Default::default(),
                None,
                None,
                None,
                Default::default(),
            )
        };
        let object_enabled = |owner| {
            world
                .visual_overrides
                .object_enabled
                .get(&owner)
                .copied()
                .unwrap_or(world.hierarchy.effectively_enabled[owner])
        };
        let controller_enabled = component_tree_scripts::controller_enabled(
            world,
            writes.as_ref().map(|writes| &writes.object_enabled),
        );
        let span = self.system_span(System::Ai);
        let staged_ai = if let Some(stage) = early_ai {
            stage
        } else if simulate && !world.ai.is_empty() {
            component_tree_scripts::stage_ai(
                world,
                time,
                next,
                staged_transforms.as_deref(),
                &controller_enabled,
                &nav_queries,
                writes.as_ref().map_or((&[], &[]), |writes| {
                    (writes.blackboard.as_slice(), writes.noises.as_slice())
                }),
                None,
            )
        } else {
            AiStage::default()
        };
        drop(span);
        // Nav Agents move after scripts have written and before the commit.
        // Explicit script destinations follow controller destinations.
        // Scenes with Navigation Areas keep them current for queries too.
        let span = self.system_span(System::Navigation);
        // Ground a script alone asks about follows the level too.
        let navigating = !world.nav_agents.is_empty()
            || !world.nav.area_cache.slots(&world.scene).is_empty()
            || world.nav.has_level();
        let staged_nav = if !navigating || (modules.is_none() && !simulate) {
            None
        } else {
            let physics = world.physics.as_ref().map(|physics| physics.borrow());
            world.nav.step(
                &NavTick {
                    agents: &world.nav_agents,
                    scene: &world.scene,
                    controller_commands: &staged_ai.commands,
                    follow_staged_parents: !world.ai.is_empty(),
                    parents: &world.hierarchy.parents,
                    world_matrices: &world.world_matrices,
                    committed: &world.local_transforms,
                    physics: physics.as_deref(),
                    dt: if simulate { dt } else { 0.0 },
                },
                writes
                    .as_ref()
                    .map_or(&[], |writes| writes.nav_commands.as_slice()),
                writes
                    .as_ref()
                    .map_or(&[], |writes| writes.nav_area_commands.as_slice()),
                &mut staged_transforms,
                &controller_enabled,
            )
        };
        drop(controller_enabled);
        drop(span);
        let span = self.system_span(System::NetSync);
        // Net Sync poses objects owned elsewhere, over scripts and Nav Agents.
        let net_view = advance.then(|| runtime.scene_flow.net.view());
        let mut staged_net_sync = net_view.as_ref().filter(|_| net_active).and_then(|view| {
            world.net_sync.step(
                &NetSyncTick {
                    view,
                    now: next,
                    fixed_dt: unscaled_dt,
                    scene: &world.scene,
                    indices: &world.object_indices,
                    committed: &world.local_transforms,
                    below: &|| world.below(),
                },
                &mut staged_transforms,
                object_enabled,
                |object| {
                    let stage = staged_predict.as_ref().map(|stage| &stage.runtime);
                    stage.unwrap_or(&world.predict).plays(object)
                },
            )
        });
        drop(span);
        // Scripts run in a batch keep their own copy of each pose; a pose
        // moved here must be handed back to them.
        force_resync |=
            staged_nav.is_some() || staged_net_sync.as_ref().is_some_and(|writes| writes.moved);
        let staged_globals = match globals
            .as_ref()
            .map(|transaction| transaction.stage())
            .transpose()
        {
            Ok(staged) => staged.flatten(),
            Err(error) => {
                if use_batch {
                    mark_batch_slots_attempted(&mut modules, batch_ran_upto, None, next);
                }
                return Err(self.error(error, Phase::Commit, DiagnosticCode::InvalidOutput));
            }
        };
        // Triggers scripts set on synced Animators this game owns, and
        // warnings for writes to Animators that follow another game.
        let mut anim_triggers = Vec::new();
        let mut anim_warnings = Vec::new();
        if let Some(writes) = writes.as_ref().filter(|w| !w.animator_writes.is_empty()) {
            if let Some(anim_states) = staged_animator_states.as_mut() {
                let mut dirty = vec![(false, false); world.animations.len()];
                for write in &writes.animator_writes {
                    let idx = write.animator_index();
                    if follows(idx) {
                        anim_warnings.push(format!(
                            "{}: Animator writes are ignored while another game controls it \
                             with Sync Animator; check host.net.is_owner first",
                            world.animations[idx].object_id
                        ));
                        continue;
                    }
                    if let animator::AnimatorWrite::SetTrigger {
                        param_index,
                        active: true,
                        ..
                    } = write
                    {
                        if staged_anim_follow.is_some() {
                            anim_triggers.push((idx, *param_index));
                        }
                    }
                    let (p, played) = animator::apply_animator_write(
                        &world.animations[idx],
                        &mut anim_states[idx],
                        write,
                    );
                    dirty[idx].0 |= p;
                    dirty[idx].1 |= played;
                }
                let mut scratch = world.pose_scratch.borrow_mut();
                for (idx, (params_dirty, explicit_play)) in dirty.into_iter().enumerate() {
                    if !params_dirty && !explicit_play {
                        continue;
                    }
                    let animator = world.animations[idx].component_id.as_str();
                    if let Some(loose) = &staged_loose {
                        loose.before_sample(
                            Some(animator),
                            staged_transforms
                                .get_or_insert_with(|| world.local_transforms.as_ref().clone()),
                        );
                    }
                    match &world.animations[idx].mode {
                        ResolvedAnimatorMode::SingleClip {
                            clip,
                            resolved_tracks,
                            looping,
                        } => {
                            if let Some(time) = single_clip_times[idx] {
                                let transforms = staged_transforms
                                    .get_or_insert_with(|| world.local_transforms.as_ref().clone());
                                anim_states[idx].step_from_pose(0.0, transforms);
                                clip.apply_indexed(
                                    resolved_tracks,
                                    *looping,
                                    time * anim_states[idx].playback_speed,
                                    transforms,
                                )
                                .map_err(|error| {
                                    diag(
                                        DiagnosticCode::InvalidOutput,
                                        Phase::Commit,
                                        &error.to_string(),
                                    )
                                })?;
                                animator::hold_single_clip_root(
                                    &world.animations[idx],
                                    &anim_states[idx],
                                    transforms,
                                );
                                anim_states[idx].apply_from_pose(transforms);
                            }
                        }
                        ResolvedAnimatorMode::StateMachine(sm) => {
                            if params_dirty && !explicit_play {
                                animator::evaluate_transitions(sm, &mut anim_states[idx]);
                            }
                            if anim_states[idx].started {
                                let transforms = staged_transforms
                                    .get_or_insert_with(|| world.local_transforms.as_ref().clone());
                                anim_states[idx].step_from_pose(0.0, transforms);
                                animator::sample_state_machine(
                                    sm,
                                    &anim_states[idx],
                                    &world.authored_transforms,
                                    &mut scratch,
                                    transforms,
                                )
                                .map_err(|error| {
                                    diag(
                                        DiagnosticCode::InvalidOutput,
                                        Phase::Commit,
                                        &error.to_string(),
                                    )
                                })?;
                                anim_states[idx].apply_from_pose(transforms);
                            }
                        }
                    }
                    if let Some(loose) = &mut staged_loose {
                        loose.after_sample(
                            Some(animator),
                            &world.local_transforms,
                            staged_transforms
                                .get_or_insert_with(|| world.local_transforms.as_ref().clone()),
                            0.0,
                        );
                    }
                }
            }
        }
        // Running Animators that start again from the pose they are in.
        // One that is off starts in the rebuild that switches it on.
        let from_pose = writes
            .as_ref()
            .map_or(&EMPTY_FROM_POSE, |writes| &writes.animators_from_pose);
        for (id, request) in from_pose {
            let row = world
                .animations
                .iter()
                .position(|animation| animation.component_id == *id);
            let (Some(idx), Some(anim_states)) = (row, staged_animator_states.as_mut()) else {
                continue;
            };
            if follows(idx) {
                anim_warnings.push(format!(
                    "{}: Animator writes are ignored while another game controls it \
                     with Sync Animator; check host.net.is_owner first",
                    world.animations[idx].object_id
                ));
                continue;
            }
            world.play_from_pose(
                &world.animations[idx],
                &mut anim_states[idx],
                *request,
                (&world.scene, &world.hierarchy),
                Some,
                staged_transforms.get_or_insert_with(|| world.local_transforms.as_ref().clone()),
            )?;
            if let Some((loose, local)) = staged_loose.as_mut().zip(staged_transforms.as_mut()) {
                loose.started_from_pose(id, &world.scene, &world.local_transforms, local);
            }
            force_resync = true;
        }
        if !writes.as_ref().is_none_or(|w| w.animator_writes.is_empty()) {
            force_resync = true;
        }
        if has_external_xform {
            force_resync = true;
        }
        // Bones scripts gave to physics or back.
        world.stage_loose(
            &mut staged_loose,
            writes.as_ref(),
            staged_animator_states
                .as_deref()
                .unwrap_or(&world.animator_states),
            &follows,
            net_view
                .as_ref()
                .filter(|_| net_active)
                .map(|view| &*view.state),
            &mut staged_transforms,
            if simulate { dt } else { 0.0 },
            &mut anim_warnings,
        );
        // Two Bone IK bends its chains last, over every other writer.
        let span = self.system_span(System::TwoBoneIk);
        let staged_ik = (!world.two_bone_ik.is_empty()).then(|| {
            let physics = world.physics.as_ref().map(|physics| physics.borrow());
            world.two_bone_ik.step(
                &PoseTick {
                    committed: &world.local_transforms,
                    parents: &world.hierarchy.parents,
                    weights: writes.as_ref().map(|writes| &writes.two_bone_ik_weights),
                    looks: writes.as_ref().map(|writes| &writes.look_at),
                    physics: physics.as_deref(),
                    dt: elapsed,
                    ease: &animators_ease(
                        staged_animator_states
                            .as_deref()
                            .unwrap_or(&world.animator_states),
                    ),
                },
                object_enabled,
                &mut staged_transforms,
            )
        });
        force_resync |= staged_ik.as_ref().is_some_and(|staged| staged.moved);
        if let Some((loose, local)) = staged_loose.as_mut().zip(staged_transforms.as_mut()) {
            loose.after_ik(&world.local_transforms, local);
        }
        drop(span);
        let camera_switch = writes
            .as_ref()
            .and_then(|writes| writes.cameras.switch.as_ref());
        let camera_presentation = CameraPresentation::stage(
            &runtime.draw_frame,
            camera_switch,
            world.draw_plan.has_camera_areas(),
        );
        // The blend shapes Animators play; a weight a script set goes over.
        let played = staged_animator_states
            .as_ref()
            .filter(|_| {
                simulate
                    || writes
                        .as_ref()
                        .is_some_and(|w| !w.animator_writes.is_empty())
            })
            .and_then(|states| {
                world.play_shapes(states, &single_clip_times, &timeline_writes.clips)
            });
        let shown_overrides = played.as_ref().unwrap_or(&world.visual_overrides);
        let (mut trial_overrides_owned, visual_changed) = if let Some(writes) = writes.as_ref() {
            // Without scripts only a Timeline's keyed values write here.
            let lookup = modules.as_ref().map(|modules| &*modules.lookup);
            if lookup.is_some() || has_visual_writes(writes) {
                let (next_overrides, changed) =
                    build_trial_overrides(shown_overrides, Some(writes), lookup);
                (Some(next_overrides), changed)
            } else {
                (played, false)
            }
        } else {
            (played, false)
        };
        let layer_overrides = stage_layer_overrides(
            &world.scene,
            world.layer_overrides.as_ref(),
            writes.as_ref(),
        );
        let scene_with_enabled =
            scene_with_write_toggles(&world.scene, writes.as_ref()).or_else(|| {
                world
                    .lifecycle_pending
                    .then(|| world.scene.as_ref().clone())
            });
        let span = self.system_span(System::Transforms);
        let breaks_land = !break_plan.is_empty();
        let mut net_warnings = anim_warnings;
        net_warnings.append(&mut break_warnings);
        let mut peer_warnings = staged_net_sync
            .as_mut()
            .map_or_else(Vec::new, |writes| std::mem::take(&mut writes.warnings));
        peer_warnings.append(&mut peer_faults.warnings);
        let mut spawned_hidden = Vec::new();
        let pre_commit: Result<_, Diagnostic> = (|| {
            let trial_overrides = trial_overrides_owned
                .as_ref()
                .unwrap_or(&world.visual_overrides);
            let net_spawns = net_view.as_ref().map_or(&[][..], |view| &view.spawns[..]);
            // Asked for only when something cannot stand where it is.
            let placed = || {
                world.placed(
                    net_view.as_ref().map(|view| &*view.state),
                    staged_net_sync.as_ref(),
                    staged_predict
                        .as_ref()
                        .map_or(&world.predict, |stage| &stage.runtime),
                )
            };
            let (rebuilt, rebuilt_physics) = if !topology.is_empty()
                || scene_with_enabled.is_some()
                || !net_spawns.is_empty()
            {
                let (session, slots) =
                    ObjectSession::for_rebuild(modules.as_deref(), &world.scene, &world.hierarchy);
                // Kept for another try only when a spawn may need one.
                let spawns = component_net_stand::has_spawns(net_spawns);
                let (mut topology, mut scene_with_enabled) = (topology, scene_with_enabled);
                if let Some(due) = world.parts.due() {
                    due.put_back(&mut topology, &session, world);
                }
                let contained = self.plays_on_after_peer_faults();
                let ticks = self.tick_count.get();
                let (rebuilt, physics, warnings, hidden, refused) =
                    component_net_stand::sift_spawns(
                        net_spawns,
                        &mut peer_warnings,
                        contained,
                        |actions| {
                            let mut topology = if spawns {
                                topology.clone()
                            } else {
                                std::mem::take(&mut topology)
                            };
                            let enabled = if spawns {
                                scene_with_enabled.as_ref().map(Cow::Borrowed)
                            } else {
                                scene_with_enabled.take().map(Cow::Owned)
                            };
                            let (mut warnings, mut hidden) = (Vec::new(), Vec::new());
                            crate::net_spawn::receive(
                                &mut topology,
                                actions,
                                &session,
                                &world.scene,
                                &world.object_indices,
                                &mut warnings,
                                |root| {
                                    net_view.as_ref().is_some_and(|view| {
                                        NetSyncRuntime::starts_hidden(&view.state, root)
                                    })
                                },
                                &mut hidden,
                            );
                            let build = |engine: &mut Self, (topology, enabled): (_, _)| {
                                let rebuilt = world.rebuild_population(
                                    engine,
                                    topology,
                                    enabled,
                                    staged_transforms
                                        .as_deref()
                                        .unwrap_or(&world.local_transforms),
                                    trial_overrides,
                                    &runtime.authoring,
                                    &session,
                                    &slots,
                                    runtime.draw_frame.scene().revision,
                                    from_pose,
                                    placed,
                                )?;
                                let physics = rebuilt.as_ref().map(|population| {
                                    world.rebuild_physics(
                                        population,
                                        engine.limits.fixed_dt,
                                        breaks_land,
                                        CollisionLayers {
                                            settings: runtime.scene_flow.physics_settings(),
                                            overrides: layer_overrides
                                                .as_deref()
                                                .or(world.layer_overrides.as_deref()),
                                        },
                                    )
                                });
                                Ok((rebuilt, physics.transpose()?))
                            };
                            let changes = (topology, enabled);
                            let ((rebuilt, physics), refused) =
                                component_parts::with_parts_that_fit(self, changes, build)
                                    .inspect_err(|_| {
                                        if contained {
                                            self.forget_failure(ticks);
                                        }
                                    })?;
                            Ok((rebuilt, physics, warnings, hidden, refused))
                        },
                    )?;
                if let Some(due) = world.parts.due() {
                    due.refuse(refused);
                }
                net_warnings.extend(warnings);
                spawned_hidden = hidden;
                (rebuilt, physics)
            } else {
                (None, None)
            };
            let mut held = rebuilt
                .as_ref()
                .map_or_else(Vec::new, |rebuilt: &RebuiltPopulation| rebuilt.held.clone());

            // A script's Game UI Follow needs the world positions, as a tint
            // does. A flare does too, and takes the light beside it.
            let mesh_tint_changed = trial_overrides_owned.as_ref().is_some_and(|next| {
                next.meshes != world.visual_overrides.meshes
                    || next.flares != world.visual_overrides.flares
                    || next.lights_2d != world.visual_overrides.lights_2d
                    || next.lights != world.visual_overrides.lights
                        && world.draw_plan.has_flares(&world.scene)
                    || next.shapes != world.visual_overrides.shapes
                    || ui_follow_changed(&next.ui, &world.visual_overrides.ui)
            });
            let staged_frames =
                if rebuilt.is_none() && (staged_transforms.is_some() || mesh_tint_changed) {
                    let frames = match staged_transforms.as_deref_mut() {
                        Some(local) => {
                            let (frames, moved) =
                                world.resolve_settled(local, trial_overrides, placed)?;
                            held = moved;
                            frames
                        }
                        None => world.resolve_staged_transforms(
                            &world.scene,
                            &world.hierarchy,
                            &world.colliders,
                            &world.draw_plan,
                            &world.local_transforms,
                            trial_overrides,
                        )?,
                    };
                    Some(frames)
                } else {
                    None
                };
            if !held.is_empty() {
                peer_warnings.extend(world.net_sync.hold(
                    net_view.as_ref().map(|view| &*view.state),
                    &mut staged_net_sync,
                    &held,
                    next,
                ));
            }
            let staged_light_frame =
                (rebuilt.is_none() && staged_frames.is_none() && visual_changed)
                    .then(|| {
                        runtime.draw_frame.with_lighting_overrides(
                            Some(&world.draw_plan.base_scene().lighting),
                            trial_overrides,
                        )
                    })
                    .transpose()
                    .map_err(invalid_commit)?;

            if let Some(spawned) = rebuilt
                .as_ref()
                .and_then(|population| population.spawned_scripts.as_ref())
            {
                let state = staged_state.as_ref().unwrap_or(&runtime.state);
                staged_state = Some(spawned.prepare_state(self, state)?);
            }
            if let Some(state) = &staged_state {
                state.validate_total()?;
            }
            let draw = rebuilt
                .as_ref()
                .map(|population| &population.draw)
                .or_else(|| staged_frames.as_ref().map(|(_, _, draw)| draw))
                .unwrap_or(&runtime.draw_frame);
            let listener = draw
                .audio()
                .and_then(|frame| frame.listener)
                .or_else(|| draw.transform_camera().map(Into::into));
            let mut cues = audio_cues.map_or_else(Vec::new, audio::CueTrial::take);
            if let Some(emitters) = &world.audio_emitters {
                audio::resolve_cues_component(&mut cues, listener, |binding_id| {
                    let &old_index = emitters.get(binding_id)?;
                    let matrix = if let Some(population) = &rebuilt {
                        population
                            .object_indices
                            .get(&world.scene.objects[old_index].id)
                            .map(|&new_index| &population.world[new_index])
                            .unwrap_or(&world.world_matrices[old_index])
                    } else {
                        staged_frames
                            .as_ref()
                            .map_or(&world.world_matrices[old_index], |(world, _, _)| {
                                &world[old_index]
                            })
                    };
                    Some(matrix.w_axis.truncate())
                });
            }
            for id in from_pose.keys() {
                let (scene, hierarchy) = rebuilt
                    .as_ref()
                    .map_or((&world.scene, &world.hierarchy), |population| {
                        (&population.scene, &population.hierarchy)
                    });
                if let Some((owner, body)) = animator_from_pose::still_limp(scene, hierarchy, id) {
                    net_warnings.push(format!(
                        "{owner}: play_from_pose: the Rigid Body on {body} is still Dynamic, \
                         so it stays limp; set its body_type to \"kinematic\""
                    ));
                }
            }
            self.check_cancelled()?;
            let observations = queries.map_or_else(Vec::new, |queries| queries.observations.take());
            Ok((
                rebuilt,
                rebuilt_physics,
                staged_frames,
                staged_light_frame,
                cues,
                observations,
            ))
        })();
        let (rebuilt, rebuilt_physics, staged_frames, staged_light_frame, cues, observations) =
            match pre_commit {
                Ok(ok) => ok,
                Err(err) => {
                    if use_batch {
                        mark_batch_slots_attempted(&mut modules, batch_ran_upto, None, next);
                    }
                    return Err(err);
                }
            };
        let sweep_debug = (debug_epoch != 0 && simulate).then(|| {
            let world = runtime
                .component_world
                .as_ref()
                .expect("component world checked above");
            world.physics.as_ref().zip(writes.as_ref()).map_or_else(
                || (Vec::new(), false),
                |(physics, writes)| {
                    physics
                        .borrow()
                        .debug_sweeps(&world.scene, &writes.character_moves)
                },
            )
        });
        let world_mut = runtime
            .component_world
            .as_mut()
            .expect("component world checked above");
        let mut nav_warning = None;
        if let Some(nav) = staged_nav {
            world_mut.nav = nav;
            nav_warning = world_mut.nav.warning.take();
        }
        world_mut.nav.adopt(nav_queries.take_baked());
        let mut tree_logs =
            component_tree_scripts::tree_logs(&world_mut.scene, staged_ai.tree_logs());
        let made = writes
            .as_ref()
            .map_or(&[][..], |writes| writes.noises.as_slice());
        if simulate {
            world_mut
                .ai
                .trees
                .commit_noises(made, staged_ai.heard(made));
        } else {
            world_mut.ai.trees.wait_noises(made);
        }
        world_mut.ai.commit(staged_ai);
        if let Some(staged) = staged_ik {
            world_mut.two_bone_ik.commit(staged);
        }
        if let Some(timeline) = staged_timeline {
            world_mut.timeline = timeline;
            net_warnings.append(&mut world_mut.timeline.unlogged);
        }
        if let Some(writes) = writes.as_ref() {
            world_mut
                .timeline
                .pending
                .extend(writes.timeline_commands.iter().cloned());
        }
        // By ID, as the population may change below.
        let hidden_objects: Option<Vec<(String, bool)>> =
            (net_hidden.is_some() || !spawned_hidden.is_empty()).then(|| {
                let after = net_hidden.iter().flat_map(|hidden| &hidden.after);
                after
                    .map(|(&index, &own)| (world_mut.scene.objects[index].id.clone(), own))
                    .chain(std::mem::take(&mut spawned_hidden))
                    .collect()
            });
        // Keep the last published draw frame until post-physics validation succeeds.
        let mut staged_draw = None;
        if let Some(loose) = staged_loose {
            world_mut.loose = Arc::new(loose);
        }
        let topology_changed = rebuilt.is_some();
        let had_pre_physics_transforms = staged_transforms.is_some();
        let layers_changed = layer_overrides.is_some();
        if let Some(layers) = layer_overrides {
            world_mut.layer_overrides = Some(layers);
        }
        if let Some(rebuilt) = rebuilt {
            for &index in &pressed {
                runtime.animation_starts[index] = Some(next);
            }
            if let Some(next_states) = staged_animator_states.take() {
                world_mut.animator_states = next_states;
            }
            if let Some(spawned) = &rebuilt.spawned_scripts {
                runtime.authoring = Arc::clone(&spawned.authoring);
            }
            runtime.kinematic_owner = rebuilt.kinematic_owner.clone();
            staged_draw = Some(rebuilt.install(
                world_mut,
                modules.as_deref_mut(),
                self,
                &mut runtime.animation_starts,
            ));
            world_mut.physics = rebuilt_physics.expect("staged topology rebuilt physics");
            let moves = world_mut.net_sync.refresh(&world_mut.scene);
            if let Some(writes) = &mut staged_net_sync {
                writes.renumber(&moves);
            }
            if let Some(follow) = &mut staged_anim_follow {
                follow.renumber(&moves);
            }
        } else if let Some((next_world, next_rot, next_draw)) = staged_frames {
            staged_draw = Some(next_draw);
            let changed_owners = if had_pre_physics_transforms && world_mut.physics.is_some() {
                staged_transforms
                    .as_deref()
                    .map_or_else(Vec::new, |next_local| {
                        let mut dirty = vec![false; world_mut.hierarchy.order.len()];
                        for (idx, (prev, next)) in world_mut
                            .local_transforms
                            .iter()
                            .zip(next_local.iter())
                            .enumerate()
                        {
                            if !same_transform(prev, next) {
                                dirty[idx] = true;
                            }
                        }
                        let mut owners = Vec::new();
                        for &idx in &world_mut.hierarchy.order {
                            if dirty[idx]
                                || world_mut.hierarchy.parents[idx]
                                    .is_some_and(|parent| dirty[parent])
                            {
                                dirty[idx] = true;
                                owners.push(idx);
                            }
                        }
                        owners
                    })
            } else {
                Vec::new()
            };
            if let Some(next_local) = staged_transforms.take() {
                let prev_local =
                    std::mem::replace(&mut world_mut.local_transforms, Arc::new(next_local));
                if let Ok(vec) = Arc::try_unwrap(prev_local) {
                    world_mut.spare_local.put(vec);
                }
            }
            let prev_world = std::mem::replace(&mut world_mut.world_matrices, Arc::new(next_world));
            if let Ok(vec) = Arc::try_unwrap(prev_world) {
                world_mut.spare_world.put(vec);
            }
            let prev_rot = std::mem::replace(&mut world_mut.world_rotations, Arc::new(next_rot));
            if let Ok(vec) = Arc::try_unwrap(prev_rot) {
                world_mut.spare_rotations.put(vec);
            }
            if !changed_owners.is_empty() {
                if let Some(physics) = world_mut.physics.as_ref() {
                    physics.borrow_mut().sync_modified_owners(
                        &world_mut.scene,
                        &world_mut.hierarchy,
                        &world_mut.local_transforms,
                        &world_mut.world_matrices,
                        &world_mut.world_rotations,
                        &world_mut.colliders,
                        &world_mut.collision_meshes,
                        &changed_owners,
                    )?;
                }
            }
        } else if let Some(frame) = staged_light_frame {
            staged_draw = Some(frame);
        }
        if !topology_changed && visual_changed {
            if let Some(next_overrides) = trial_overrides_owned.take() {
                world_mut.visual_overrides = Arc::new(next_overrides);
            }
        }
        drop(span);
        let span = self.system_span(System::Physics);
        if let Some(physics_rc) = world_mut.physics.clone() {
            let mut post_physics_local: Option<Vec<Transform>> = None;
            let mut lost = Vec::new();
            let moved = {
                let mut physics = physics_rc.borrow_mut();
                if layers_changed && !topology_changed {
                    physics.sync_collision_layers(
                        &world_mut.scene,
                        CollisionLayers {
                            settings: runtime.scene_flow.physics_settings(),
                            overrides: world_mut.layer_overrides.as_deref(),
                        },
                    );
                }
                if simulate {
                    physics.clear_pending_events();
                }
                if breaks_land {
                    physics.finish_breaks(std::mem::take(&mut break_plan));
                }
                // Dynamic bodies another game controls follow its poses.
                if let Some(view) = net_view
                    .as_ref()
                    .filter(|_| net_active || physics.has_driven())
                {
                    world_mut.net_sync.drive_bodies(
                        &view.state,
                        staged_net_sync.as_ref(),
                        &world_mut.scene,
                        &world_mut.object_indices,
                        &mut physics,
                    );
                }
                world_mut.sync_loose(&mut physics, if simulate { dt } else { 0.0 });
                if let Some(writes) = writes.as_ref() {
                    if !writes.character_moves.is_empty() {
                        physics.commit_character_moves(&writes.character_moves, dt);
                    }
                    for owner in physics.apply_lua_writes(&writes.rigid_bodies) {
                        net_warnings.push(format!(
                            "{}: RigidBody velocity, force and impulse writes are ignored \
                             while another game controls it; check host.net.is_owner first",
                            world_mut.scene.objects[owner].id
                        ));
                    }
                    physics.apply_joint_motor_writes(&writes.joint_motors);
                    physics.apply_joint_restores(&writes.joint_restores);
                    physics.request_breaks(&writes.breaks);
                    physics.apply_force_volume_writes(&writes.force_volumes);
                    physics.apply_vehicle_inputs(&writes.vehicle_inputs);
                    for (id, seconds) in &writes.drops {
                        physics.drop_through(id, *seconds);
                    }
                }
                if simulate && physics.has_simulation() {
                    let water_time = runtime.scene_flow.time() as f32;
                    physics.apply_water(&world_mut.scene, &world_mut.world_matrices, water_time);
                    physics.apply_force_volumes(
                        &world_mut.scene,
                        &world_mut.hierarchy,
                        &world_mut.world_matrices,
                        &world_mut.world_rotations,
                        dt,
                    );
                    if physics.feels_wind() {
                        let wind = runtime.scene_flow.wind_now();
                        let field = world_mut.air.field(
                            &world_mut.scene,
                            &world_mut.hierarchy.parents,
                            &world_mut.visual_overrides,
                            &world_mut.world_matrices,
                            (wind, water_time),
                        );
                        physics.apply_wind(&field);
                    }
                    physics.update_vehicles(dt);
                    physics.step(dt);
                    let moved = physics.write_back_transforms(
                        &world_mut.hierarchy,
                        &world_mut.world_matrices,
                        &world_mut.world_rotations,
                        &world_mut.local_transforms,
                        &mut post_physics_local,
                        |committed| world_mut.spare_local.clone_from(committed),
                        world_mut.met_others.then_some(&mut lost),
                    )?;
                    let wheels = physics.has_vehicles()
                        && physics.pose_wheels(
                            &world_mut.scene,
                            &world_mut.world_matrices,
                            &world_mut.local_transforms,
                            &mut post_physics_local,
                            |committed| world_mut.spare_local.clone_from(committed),
                        )?;
                    moved || wheels
                } else {
                    false
                }
            };
            if moved {
                force_resync = true;
                let mut next_local = post_physics_local.expect("moved guarantees local");
                let predict = staged_predict
                    .as_ref()
                    .map_or(&world_mut.predict, |stage| &stage.runtime);
                let ((next_world, next_rot, next_draw), held) = world_mut.resolve_after_physics(
                    &mut next_local,
                    || {
                        world_mut.placed(
                            net_view.as_ref().map(|view| &*view.state),
                            staged_net_sync.as_ref(),
                            predict,
                        )
                    },
                    &mut lost,
                )?;
                peer_warnings.extend(world_mut.net_sync.hold(
                    net_view.as_ref().map(|view| &*view.state),
                    &mut staged_net_sync,
                    &held,
                    next,
                ));
                staged_draw = Some(next_draw);
                let prev_local =
                    std::mem::replace(&mut world_mut.local_transforms, Arc::new(next_local));
                if let Ok(vec) = Arc::try_unwrap(prev_local) {
                    world_mut.spare_local.put(vec);
                }
                let prev_world =
                    std::mem::replace(&mut world_mut.world_matrices, Arc::new(next_world));
                if let Ok(vec) = Arc::try_unwrap(prev_world) {
                    world_mut.spare_world.put(vec);
                }
                let prev_rot =
                    std::mem::replace(&mut world_mut.world_rotations, Arc::new(next_rot));
                if let Ok(vec) = Arc::try_unwrap(prev_rot) {
                    world_mut.spare_rotations.put(vec);
                }
            }
            net_warnings.extend(world_mut.halt_lost(&lost));
        }
        drop(span);
        // No profiler span: Navigation records once, in its step.
        NavRuntime::settle(world_mut);
        if !topology_changed {
            for index in pressed {
                runtime.animation_starts[index] = Some(next);
            }
        }
        if let Some(next_anim_states) = staged_animator_states {
            world_mut.animator_states = next_anim_states;
        }
        if let Some(draw) = staged_draw {
            runtime.draw_frame = draw;
        }
        // Groups move after everything that moves their members, and before
        // anything that reads where a target is. Like the cameras below, they
        // have no profiler span: Transforms records once, before physics.
        world_mut.place_target_groups(&mut runtime.draw_frame)?;
        // Members scripts added or removed count from the next tick.
        if let Some(writes) = writes.as_ref() {
            world_mut.target_groups.commit(&writes.target_groups);
        }
        // Areas test the positions this tick committed; their switch wins
        // over a script's, which applies beneath a holding area.
        let area_switch = world_mut
            .update_camera_area(&mut runtime.draw_frame, advance)
            .map_err(invalid_commit)?;
        world_mut.publish_chase_cameras(
            &mut runtime.draw_frame,
            previous_chase.as_ref(),
            chase_dt,
            Some(LookInput {
                frame: Some(&validated),
                writes: writes.as_ref().map(|writes| &writes.cameras.looks),
            }),
        );
        if let Some(presentation) = camera_presentation {
            presentation.commit(
                &mut runtime.draw_frame,
                world_mut,
                area_switch.as_ref().or(camera_switch),
            );
        }
        world_mut.publish_object_layers(
            &mut runtime.draw_frame,
            runtime.scene_flow.physics_settings(),
        );
        let span = self.system_span(System::Particles);
        // Kept apart, as this tick's script logs replace the runtime's below.
        let mut path_logs = world_mut.path_warnings.take();
        let mut particle_logs = Vec::new();
        let hit_listeners = component_particle_hits::listeners(world_mut, modules.as_deref());
        world_mut.publish_particles(
            &mut runtime.draw_frame,
            &mut particle_logs,
            elapsed,
            runtime.scene_flow.time(),
            runtime.scene_flow.wind_now(),
            writes
                .as_ref()
                .map_or(&[], |writes| writes.particles.as_slice()),
            writes
                .as_ref()
                .map_or(&[], |writes| writes.sprites.as_slice()),
            &hit_listeners,
        );
        drop(span);
        world_mut.publish_shakes(
            &mut runtime.draw_frame,
            writes
                .as_ref()
                .map_or(&[], |writes| writes.cameras.shakes.as_slice()),
            if advance { next } else { runtime.tick },
            runtime.scene_flow.time(),
            runtime.scene_flow.shake_scale(),
        );
        runtime
            .draw_frame
            .set_shader_time(runtime.scene_flow.time() as f32);
        world_mut.publish_fade(&mut runtime.draw_frame);
        component_input_device::publish_language(
            &runtime.scene_flow,
            &mut runtime.draw_frame,
            &mut runtime.source_audio,
        );
        runtime.scene_flow.publish_post(&mut runtime.draw_frame);
        let span = self.system_span(System::Audio);
        let audio_paused = runtime.scene_flow.mixer().paused
            || runtime.ui_session.paused
            || runtime.scene_flow.scale() == 0.0;
        runtime
            .scene_flow
            .advance_bus_fades(if simulate { unscaled_dt } else { 0.0 }, audio_paused);
        runtime.source_audio.beat = beat;
        let commands = runtime.source_audio.commit(
            runtime.draw_frame.audio().map(AsRef::as_ref),
            &self.sound_durations,
            if simulate { unscaled_dt } else { 0.0 },
            &timeline_writes.audio(
                writes
                    .as_ref()
                    .map_or(&[], |writes| writes.audio.as_slice()),
            ),
            runtime.scene_flow.mixer(),
            runtime.scene_flow.mixer().paused
                || runtime.ui_session.paused
                || runtime.scene_flow.scale() == 0.0,
        );
        // After the commit, so a source started this tick has its shift
        // and its first ray.
        let physics = world_mut.physics.as_ref().map(|physics| physics.borrow());
        runtime.source_audio.publish_motion(
            &mut runtime.draw_frame,
            if simulate { dt } else { 0.0 },
            Some(world_mut.sound_walls(physics.as_deref())),
        );
        drop(physics);
        runtime.audio_batch =
            (!(cues.is_empty() && commands.is_empty())).then_some(super::AudioBatch {
                tick: if advance { next } else { runtime.tick },
                commit_revision,
                cues,
                commands,
            });
        drop(span);
        if advance {
            runtime.tick = next;
            runtime.scene_flow.advance(dt);
            runtime.scene_flow.begin_game_var_tick();
            runtime.last_step_commit_revision = Some(commit_revision);
        }
        let session_changed = net_view.as_ref().is_some_and(|view| {
            let mut events = view.events.iter();
            events.any(|event| matches!(event, crate::net::NetEvent::Status { .. }))
        });
        let arrivals = net_view
            .as_ref()
            .filter(|view| net_active && !view.spawns.is_empty())
            .cloned();
        if let Some(mut view) = net_view {
            net_warnings.extend(view.warnings.iter().cloned());
            if net_messages_dropped > 0 {
                Arc::make_mut(&mut view.state).dropped_messages += net_messages_dropped;
            }
            runtime.scene_flow.net.consume(view);
        }
        runtime.scene_flow.commit(scene_writes);
        if advance {
            runtime.scene_flow.end_load_tick();
        }
        if let Some(stage) = staged_predict {
            world_mut.predict = stage.runtime;
            net_warnings.extend(stage.warnings);
            runtime.scene_flow.net.push(stage.commands);
            if topology_changed {
                let kept = &world_mut.object_indices;
                world_mut.predict.retain(|object| kept.contains_key(object));
            }
            runtime
                .scene_flow
                .net
                .set_predicted(world_mut.predict.states(), world_mut.predict.corrections());
        } else if session_changed {
            world_mut.predict.end_session();
        }
        if topology_changed {
            let net_sync = &world_mut.net_sync;
            runtime
                .scene_flow
                .net
                .retain_values(|object| net_sync.contains(object));
        }
        if let Some(hidden) = hidden_objects {
            world_mut.net_sync.commit_hidden(&hidden);
        }
        if advance && !net_active && topology_changed {
            // Before any game joins, so that one that does starts without
            // what it is not sent.
            let limits = world_mut.net_sync.limits(
                runtime.scene_flow.net.state(),
                &world_mut.scene,
                &world_mut.object_indices,
            );
            runtime.scene_flow.net.push(limits);
        }
        world_mut.met_others |= !runtime.scene_flow.net.state().peers.is_empty();
        if net_active && advance {
            let joined = staged_net_sync.as_ref().is_some_and(|writes| writes.joined);
            if let Some(writes) = staged_net_sync {
                world_mut.net_sync.commit(writes);
            }
            let anim_follow = staged_anim_follow.is_some();
            if let Some(follow) = staged_anim_follow {
                world_mut.net_sync.commit_animators(follow);
            }
            if let Some(view) = arrivals {
                world_mut
                    .net_sync
                    .arrive(&view, next, &world_mut.scene, &world_mut.object_indices);
            }
            // The host's word on who is sent what goes ahead of the poses.
            let limits = world_mut.net_sync.limits(
                runtime.scene_flow.net.state(),
                &world_mut.scene,
                &world_mut.object_indices,
            );
            runtime.scene_flow.net.push(limits);
            let physics = world_mut.physics.as_ref().map(|physics| physics.borrow());
            let relevance = world_mut.net_sync.relevance(
                &RelevanceTick {
                    state: runtime.scene_flow.net.state(),
                    now: next,
                    fixed_dt: unscaled_dt,
                    scene: &world_mut.scene,
                    indices: &world_mut.object_indices,
                    parents: &world_mut.hierarchy.parents,
                    enabled: &world_mut.hierarchy.effectively_enabled,
                    committed: &world_mut.local_transforms,
                    world: &world_mut.world_matrices,
                    animations: &world_mut.animations,
                    animator_states: &world_mut.animator_states,
                },
                |owner| {
                    physics
                        .as_ref()
                        .and_then(|physics| physics.simulated_velocity(owner))
                },
            );
            drop(physics);
            runtime.scene_flow.net.push_relevance(relevance);
            if anim_follow {
                let sends = world_mut.net_sync.animator_sends(
                    runtime.scene_flow.net.state(),
                    next,
                    joined,
                    unscaled_dt,
                    &world_mut.scene,
                    &world_mut.object_indices,
                    &world_mut.animations,
                    &world_mut.animator_states,
                    &anim_triggers,
                    |owner| world_mut.hierarchy.effectively_enabled[owner],
                );
                runtime.scene_flow.net.push(sends);
            }
            let physics = world_mut.physics.as_ref().map(|physics| physics.borrow());
            let sends = world_mut.net_sync.sends(
                runtime.scene_flow.net.state(),
                next,
                joined,
                unscaled_dt,
                &world_mut.scene,
                &world_mut.object_indices,
                &world_mut.local_transforms,
                |owner| world_mut.hierarchy.effectively_enabled[owner],
                |owner| {
                    physics
                        .as_ref()
                        .and_then(|physics| physics.simulated_velocity(owner))
                },
            );
            drop(physics);
            runtime.scene_flow.net.push(sends);
        }
        // A language set in this pass shows in the frame it produced.
        runtime.publish_ui_text();
        runtime.scene_flow.publish_post(&mut runtime.draw_frame);
        if let Some(globals) = globals {
            globals.commit(staged_globals);
        }
        runtime.commit_revision = commit_revision;
        if let Some(writes) = &writes {
            writes.ui_controls.commit(runtime, commit_revision);
        }
        runtime.query_observations = observations;
        cursor.apply(&mut runtime.cursor);
        runtime
            .scene_flow
            .commit_saved_bindings(binding_command.as_ref(), devices.binding_change.as_ref());
        if let Some(stage) = control_stage {
            control_sets.commit(stage, runtime.input_bindings.actions());
        }
        runtime.control_sets = control_sets;
        runtime.interactions = interactions;
        runtime.touches = touches;
        if rumble.is_some() {
            runtime.rumble_command = rumble;
        }
        runtime.input_bindings = if binding_command == Some(BindingCommand::Reset) {
            Arc::new(binding_view.reset())
        } else {
            binding_view
        };
        runtime.binding_command = binding_command;
        if let Some(next_state) = staged_state {
            runtime.state = next_state;
        }
        runtime.script_logs = script_logs;
        runtime.script_logs.append(&mut tree_logs);
        runtime.script_logs.append(&mut particle_logs);
        runtime.script_logs.append(&mut path_logs);
        if !(net_warnings.is_empty() && peer_warnings.is_empty()) {
            let now = next as f64 * self.limits.fixed_dt;
            let mut warnings = runtime.scene_flow.net.new_peer_warnings(peer_warnings, now);
            warnings.extend(runtime.scene_flow.net.new_warnings(&net_warnings, now));
            crate::net_spawn::log_warnings(&mut runtime.script_logs, warnings);
        }
        if let Some(warning) = nav_warning {
            crate::net_spawn::log_warnings(&mut runtime.script_logs, vec![warning]);
        }
        if let Some(modules) = &mut modules {
            if use_batch && !force_resync && !topology_changed {
                if let Some(batch) = &modules.batch {
                    batch.resync_poses.set(false);
                }
            }
            if advance {
                modules.tick = next;
            } else if modules.max_attempt == next {
                for module in modules.instances.iter_mut().flatten() {
                    if module.last_attempt == next {
                        module.last_attempt = runtime.tick;
                    }
                }
                modules.max_attempt = runtime.tick;
            }
            if !use_batch && (force_resync || had_pre_physics_transforms) {
                if let Some(batch) = &modules.batch {
                    batch.resync_poses.set(true);
                }
            }
        }
        if let Some((sweeps, truncated)) = sweep_debug {
            runtime.publish_physics_debug(sweeps, truncated);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn evaluate_component_binding(
        &mut self,
        slot: &ComponentScriptSlot,
        authoring: &Authoring,
        files: &BTreeMap<String, ScriptFile>,
        local_transforms: &[Transform],
        object_indices: &HashMap<String, usize>,
        dt: f64,
        frame: &ValidatedActionFrame,
        spatial: Option<&super::spatial_host::QueryInvocation>,
        audio: Option<&RefCell<Vec<super::AudioCue>>>,
        state: &RuntimeState,
        probe: Option<(&mut Option<Module>, Option<&Rc<ObjectSession>>)>,
    ) -> Result<BindingOutput, Diagnostic> {
        let binding = &authoring.bindings[&slot.component_id];
        let source = authoring.sources.get(&binding.source_id);
        let file = files.get(&binding.source_id);
        let result = (|| {
            let (probe, session) =
                probe.map_or((None, None), |(probe, session)| (Some(probe), session));
            let source = source.ok_or_else(|| {
                diag(
                    DiagnosticCode::MissingSource,
                    Phase::Compile,
                    "binding source is missing; repair its stable source ID",
                )
            })?;
            let group = matches!(binding.target, BindingTarget::Group(_));
            if group != (source.host_api_version == GROUP_ROTATION_HOST_API_VERSION) {
                return Err(diag(
                    DiagnosticCode::UnsupportedBackend,
                    Phase::Compile,
                    "Group targets require lua54 host API6, which only supports Group targets",
                ));
            }
            if !matches!(
                source.host_api_version,
                STATE_HOST_API_VERSION | LIFECYCLE_HOST_API_VERSION | KINEMATIC_HOST_API_VERSION
            ) && (binding.target == BindingTarget::Application
                || !binding.state_defaults.is_empty())
            {
                return Err(diag(
                    DiagnosticCode::UnsupportedBackend,
                    Phase::Compile,
                    "Application targets require API4/5; runtime state requires API4/5/7",
                ));
            }
            if !binding.commands.is_empty() && source.host_api_version != LIFECYCLE_HOST_API_VERSION
            {
                return Err(diag(
                    DiagnosticCode::UnsupportedBackend,
                    Phase::Compile,
                    "Application command declarations require lua54 host API5",
                ));
            }
            let main = match file {
                Some(file) => {
                    self.note_script_path(&binding.source_id, &file.path);
                    self.compile_lua(&binding.source_id, &file.text)
                }
                None => self.compile(&binding.source_id, source),
            }
            .map_err(|mut failure| {
                let path = file.map(|file| file.path.as_str()).or_else(|| {
                    source.label.as_deref().filter(|path| {
                        binding.source_id.starts_with("asset-lua-") && path.ends_with(".lua")
                    })
                });
                if let Some(path) = path {
                    failure.message =
                        super::bounded_message(&format!("{path}: {}", failure.message));
                    failure.context(&slot.component_id, binding, Some(source))
                } else {
                    failure
                }
            })?;
            if let Some(session) = self.debugger.borrow_mut().as_mut() {
                session.context(super::debug::Context {
                    source_id: binding.source_id.clone(),
                    source_hash: self
                        .cache
                        .get(&binding.source_id)
                        .expect("just compiled source")
                        .hash
                        .clone(),
                    binding_id: slot.component_id.clone(),
                    object_id: slot.has_object_input.then(|| slot.owner_id.clone()),
                    phase: Phase::Module,
                });
            }
            self.binding_count.set(0);
            if self.cancel.load(Ordering::SeqCst)
                || self
                    .debugger
                    .borrow()
                    .as_ref()
                    .is_some_and(super::debug::DebugSession::cancelled)
            {
                return Err(diag(
                    DiagnosticCode::Cancelled,
                    Phase::Module,
                    "behavior cancelled",
                ));
            }
            let input = slot
                .has_object_input
                .then(|| &local_transforms[slot.owner_index]);
            let mut detected = None;
            let module_probe = probe.as_ref().and_then(|_| {
                (file.is_some()
                    || (matches!(binding.target, BindingTarget::Object(_))
                        && lua_component::legacy_file_source(&binding.source_id, source)))
                .then(|| ModuleProbe {
                    source_id: &binding.source_id,
                    active: slot.active,
                    target: &mut detected,
                    session: session.expect("persistent module session"),
                    kinematic: slot.movement == ScriptMovement::KinematicSphere,
                })
            });
            let result = self.evaluate_with_module_probe(
                &main,
                input,
                &binding.properties,
                ResolveSnapshot::Component {
                    transforms: local_transforms,
                    indices: object_indices,
                },
                dt,
                HostInput {
                    api_version: source.host_api_version,
                    frame,
                    spatial,
                    audio,
                    binding_id: &slot.component_id,
                    source_id: &binding.source_id,
                    object_id: Some(&slot.owner_id),
                    state,
                },
                module_probe,
            );
            if let (Some(probe), Some(mut module)) = (probe, detected) {
                module
                    .source_hash
                    .clone_from(&self.cache[&binding.source_id].hash);
                module.call.set_source_hash(&module.source_hash);
                *probe = Some(module);
            }
            let cleanup = self
                .lua
                .create_table()
                .and_then(|empty| main.set_environment(empty));
            if let Err(e) = cleanup {
                self.cache.remove(&binding.source_id);
                drop(main);
                return match result {
                    Err(original) => Err(original),
                    Ok(_) => Err(self.error(e, Phase::Module, DiagnosticCode::Runtime)),
                };
            }
            result
        })();
        if let Some(session) = self.debugger.borrow_mut().as_mut() {
            session.clear();
        }
        if result.is_err() {
            let _ = self.lua.gc_collect();
        }
        result.map_err(|e| e.context(&slot.component_id, binding, source))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play_check::{self, CheckIdentity, Comparison, Expectation, PlayCheck, Selection};
    use crate::{Limits, LANGUAGE_ID};
    use rot_scene::component_scene::{
        AnimatorStart, CameraView, ComponentInstance, ComponentScene, Geometry, ObjectNode,
    };
    use rot_scene::{
        AnimationBinding, BehaviorBinding, BehaviorSource, Clip, ColliderRole, ColliderShape,
        DisplayProfile, LightKind,
    };
    use std::sync::atomic::AtomicBool;

    fn script_source(text: &str, api: u32) -> BehaviorSource {
        BehaviorSource {
            label: None,
            language_id: LANGUAGE_ID.into(),
            host_api_version: api,
            text: text.into(),
        }
    }

    fn base_scene(id: &str) -> ComponentScene {
        ComponentScene {
            folders: Default::default(),
            id: id.into(),
            objects: Vec::new(),
            prefabs: BTreeMap::new(),
            runtime_prefabs: BTreeMap::new(),
            open_parts: Vec::new(),
            materials: BTreeMap::new(),
            display: DisplayProfile::default(),
            background: None,
            sky: None,
            sky_image: None,
            fog: None,
            post_process: None,
            screen_color: None,
            ambient: None,
            sources: BTreeMap::new(),
            script_files: BTreeMap::new(),
            script_modules: BTreeMap::new(),
            animation_clips: BTreeMap::new(),
            timeline_sequences: BTreeMap::new(),
            actions: BTreeMap::new(),
            hud: Default::default(),
            gameplay_camera: None,
            gravity: None,
            shadow_distance: None,
            wind: None,
            baked_lighting: None,
            lightmap_texels_per_metre: None,
            physics_materials: Default::default(),
        }
    }

    const GATE_FILE_ID: &str = "sliding-gate";

    fn file_script(text: &str) -> ScriptFile {
        ScriptFile {
            asset_id: "gate-file".into(),
            path: "Scripts/gate.lua".into(),
            text: text.into(),
        }
    }

    fn shared_module_scene(text: &str) -> ComponentScene {
        use rot_scene::component_scene::ScriptSourceKind;
        use rot_scene::input::{ActionDefinition, ActionKind};
        let mut scene = base_scene("gate");
        scene.actions.insert(
            "slide".into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Button {
                    keys: Vec::new(),
                    mouse_buttons: vec![],
                    gamepad_buttons: vec![],
                },
            },
        );
        for (id, speed) in [("left", 1.0), ("right", 2.0)] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: id.into(),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: format!("{id}-script"),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: Some(ScriptSourceKind::Asset),
                        movement: Default::default(),
                        binding: BehaviorBinding {
                            source_id: "gate-file".into(),
                            target: BindingTarget::Object(id.into()),
                            enabled: true,
                            properties: BTreeMap::from([(
                                "speed".into(),
                                rot_scene::PropertyValue::Number(speed),
                            )]),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                }],
            });
        }
        let keys = scene
            .bake_script_assets_with_keys(BTreeMap::from([("gate-file".into(), file_script(text))]))
            .unwrap();
        let generated_id = &keys["gate-file"][&ScriptMovement::Ordinary];
        let file = scene.script_files.remove(generated_id).unwrap();
        scene.script_files.insert(GATE_FILE_ID.into(), file);
        for component in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let Component::Script { binding, .. } = &mut component.kind {
                binding.source_id = GATE_FILE_ID.into();
            }
        }
        scene
    }

    #[test]
    fn file_modules_start_once_in_isolation_and_retained_input_reads_each_tick() {
        use rot_scene::input::ButtonState;
        let scene = shared_module_scene(
            r#"
            local count = 0
            local button
            return {
                on_start = function(transform, props, host)
                    count = count + 1
                    button = host.button
                    transform.translation[2] = count
                end,
                on_update = function(transform, props, dt)
                    if button("slide").held then
                        count = count + 1
                        transform.translation[1] = math.abs(count) * props.speed
                    end
                end
            }
        "#,
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for id in ["left", "right"] {
            assert_eq!(runtime.object_translation(id), Some([0.0, 1.0, 0.0]));
        }
        let held = ActionFrame(BTreeMap::from([(
            "slide".into(),
            ActionValue::Button(ButtonState {
                held: true,
                pressed: true,
                released: false,
            }),
        )]));
        engine.step_with_input(&mut runtime, &held).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([2.0, 1.0, 0.0]));
        engine.step_with_input(&mut runtime, &held).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([3.0, 1.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([6.0, 1.0, 0.0]));
    }

    #[test]
    fn numbered_baked_artifacts_preserve_admission_and_unknown_versions() {
        let mut scene = shared_module_scene(
            "return {on_update = function(transform) transform.translation[1] = 2 end}",
        );
        let old_id = "asset-lua-1";
        let file = scene.script_files.remove(GATE_FILE_ID).unwrap();
        scene.sources.insert(
            old_id.into(),
            file.compatibility_source(ScriptMovement::Ordinary),
        );
        for component in scene
            .objects
            .iter_mut()
            .flat_map(|object| &mut object.components)
        {
            if let Component::Script { binding, .. } = &mut component.kind {
                binding.source_id = old_id.into();
            }
        }
        let roundtrip = |scene: &ComponentScene| {
            let mut bytes = Vec::new();
            scene.write_json(&mut bytes).unwrap();
            let decoded = ComponentScene::read_json(bytes.as_slice()).unwrap();
            assert_eq!(&decoded, scene);
            decoded
        };
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&roundtrip(&scene), 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([2.0, 0.0, 0.0]));

        scene.sources.get_mut(old_id).unwrap().host_api_version = 99;
        let error = engine.reset_component(&roundtrip(&scene), 0).unwrap_err();
        assert_eq!(error.code, DiagnosticCode::UnsupportedBackend);
    }

    #[test]
    fn retained_object_handles_read_committed_local_transforms_through_reload() {
        let mut scene = shared_module_scene(
            r#"
            local beacon, find
            return {
                on_start = function(transform, props, host)
                    find = host.find
                    beacon = find("Beacon")
                    if props.speed == 1 then
                        transform.translation[1] = 4
                    else
                        transform.translation[1] = beacon.transform.translation[1]
                        transform.translation[2] = find("left").transform.translation[1]
                        if find("beacon") ~= nil or find("missing") ~= nil then
                            transform.translation[3] = 99
                        end
                    end
                end,
                on_update = function(transform, props)
                    if props.speed == 1 then
                        transform.translation[1] = transform.translation[1] + 1
                    else
                        local copy = beacon.transform
                        copy.translation[1] = 100
                        transform.translation[1] = beacon.transform.translation[1]
                        transform.translation[2] = find("duplicate").transform.translation[1]
                    end
                end,
            }
        "#,
        );
        let parent = "offset-parent";
        scene.objects[0].name = "Beacon".into();
        scene.objects[0].parent = Some(parent.into());
        scene.objects[0].transform.translation[0] = 2.0;
        scene.objects[1].name = "left".into();
        for (id, name, x) in [
            ("duplicate", "Beacon", 9.0),
            (parent, "Offset Parent", 100.0),
        ] {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: id.into(),
                name: name.into(),
                enabled: true,
                parent: None,
                transform: Transform {
                    translation: [x, 0.0, 0.0],
                    ..Transform::default()
                },
                components: Vec::new(),
            });
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([4.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([2.0, 2.0, 0.0]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("right"), Some([4.0, 9.0, 0.0]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([6.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([5.0, 9.0, 0.0]));

        let replacement = file_script(
            r#"
            local beacon, start
            return {
                on_start = function(transform, props, host)
                    beacon = host.find("Beacon")
                    start = beacon.transform.translation[1]
                end,
                on_update = function(transform, props)
                    transform.translation[1] = beacon.transform.translation[1] + props.speed
                    transform.translation[2] = start
                end,
            }
        "#,
        );
        assert!(engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement)
            .unwrap());
        assert_eq!(runtime.tick(), 2);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("right"), Some([8.0, 6.0, 0.0]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("right"), Some([9.0, 6.0, 0.0]));
    }

    fn add_test_object(
        scene: &mut ComponentScene,
        id: &str,
        parent: Option<&str>,
        components: Vec<ComponentInstance>,
    ) {
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: parent.map(str::to_owned),
            transform: Transform::default(),
            components,
        });
    }

    #[test]
    fn net_sync_replicates_ai_navigation_and_keeps_remote_pose_authoritative() {
        use crate::net::{NetCommand, NetEvent, NetStatus};
        use crate::physics::tests::box_object;
        use rot_scene::ai_controller::{AiAction, AiController, AiState};
        use rot_scene::navigation::NavAgent;
        use rot_scene::net_sync::NetSync;

        let part = |id: &str, kind| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind,
        };
        let mut scene = base_scene("networked-guard");
        scene.objects.push(box_object(
            "floor",
            [0.0, -0.5, 0.0],
            [10.0, 0.5, 10.0],
            None,
        ));
        let mut guard = box_object("guard", [0.0, 0.5, 0.0], [0.3, 0.5, 0.3], None);
        guard.components.extend([
            part("guard-nav", Component::NavAgent(NavAgent::default())),
            part("guard-sync", Component::NetSync(NetSync::default())),
            part(
                "guard-ai",
                Component::AiController(AiController {
                    entry: "walk".into(),
                    states: vec![AiState {
                        id: "walk".into(),
                        name: "Walk".into(),
                        action: AiAction::MoveTo { tag: "goal".into() },
                        transitions: Vec::new(),
                    }],
                }),
            ),
        ]);
        let guard_row = scene.objects.len();
        scene.objects.push(guard);
        add_test_object(&mut scene, "goal", None, Vec::new());
        let goal = scene.objects.last_mut().unwrap();
        goal.tags.push("goal".into());
        goal.transform.translation[0] = 4.0;

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut host = engine.reset_component(&scene, 0).unwrap();
        host.set_net_inbox(vec![
            NetEvent::Status {
                status: NetStatus::Hosting,
                id: Some(1),
                error: None,
            },
            NetEvent::PeerJoined(2),
        ]);
        engine.step(&mut host).unwrap();
        let host_pose = host.object_translation("guard").unwrap();
        assert!(
            host_pose[0] > 0.0,
            "scriptless controller moved on the owner"
        );
        let (tick, objects) = host
            .take_net_outbox()
            .into_iter()
            .find_map(|command| match command {
                NetCommand::Sync { tick, objects } => Some((tick, objects)),
                _ => None,
            })
            .expect("owner sent its committed AI movement");
        assert_eq!(objects[0].object, "guard");
        assert_eq!(objects[0].translation, host_pose);

        let mut client = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut client).unwrap();
        assert_eq!(client.object_translation("guard"), Some(host_pose));
        client.set_net_inbox(vec![
            NetEvent::Status {
                status: NetStatus::Connected,
                id: Some(2),
                error: None,
            },
            NetEvent::PeerJoined(1),
            NetEvent::Sync {
                from: 1,
                tick,
                objects,
            },
        ]);
        engine.step(&mut client).unwrap();
        assert_eq!(
            client
                .ai_controller_states()
                .get("guard-ai")
                .map(String::as_str),
            Some("walk")
        );
        assert_eq!(client.object_translation("guard"), Some(host_pose));
        assert_eq!(
            client.world_matrices().unwrap()[guard_row]
                .w_axis
                .truncate()
                .as_vec3()
                .to_array(),
            host_pose,
            "the published world pose came from the owner",
        );
        assert!(client.take_net_outbox().is_empty());
    }

    fn test_light(id: &str, kind: LightKind) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Light {
                color: [1.0; 3],
                intensity: 0.25,
                kind,
                affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                cookie: None,
                light_shafts: false,
            },
        }
    }

    fn test_collider(id: &str, role: ColliderRole, shape: ColliderShape) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Collider {
                role,
                offset: [0.0; 3],
                shape,
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        }
    }

    #[test]
    fn persistent_and_numbered_sound_share_authored_cues_and_the_commit_budget() {
        use rot_scene::input::ButtonState;
        use rot_scene::{PropertyValue, SoundRef};
        let mut scene = shared_module_scene(
            r#"
            local play
            return {
                on_start = function(transform, props, host)
                    play = host.play_sound
                    for i = 1, 5 do play("confirm") end
                end,
                on_update = function(transform, props)
                    props.confirm.asset_id = "forged"
                    props.confirm.gain = 16
                    for i = 1, 5 do play("confirm") end
                    transform.translation[1] = transform.translation[1] + 1
                end,
            }
        "#,
        );
        let cue = |asset: &str, gain| {
            PropertyValue::SoundRef(SoundRef {
                asset_id: Some(asset.into()),
                gain,
                playback: Default::default(),
            })
        };
        for (object, (asset, gain)) in scene
            .objects
            .iter_mut()
            .zip([("near", 0.25), ("far", 0.75)])
        {
            let Component::Script { binding, .. } = &mut object.components[0].kind else {
                unreachable!()
            };
            binding
                .properties
                .insert("confirm".into(), cue(asset, gain));
        }
        let numbered_source = |trial_count| {
            script_source(
                &format!(
                    r#"
            return {{ update = function(transform, props, dt, host)
                local button = host.button("slide")
                if not button.released then
                    local count = dt == 0 and {trial_count} or (button.held and 55 or 54)
                    for i = 1, count do host.play_sound("confirm") end
                end
                return transform
            end }}
        "#
                ),
                super::super::INPUT_HOST_API_VERSION,
            )
        };
        add_test_object(
            &mut scene,
            "numbered",
            None,
            vec![ComponentInstance {
                id: "z-numbered".into(),
                enabled: true,
                kind: Component::Script {
                    source_kind: None,
                    movement: Default::default(),
                    binding: BehaviorBinding {
                        source_id: "numbered-cue".into(),
                        target: BindingTarget::Object("numbered".into()),
                        enabled: true,
                        properties: BTreeMap::from([("confirm".into(), cue("other", 0.5))]),
                        state_defaults: Default::default(),
                        commands: Default::default(),
                    },
                },
            }],
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        scene
            .sources
            .insert("numbered-cue".into(), numbered_source(55));
        let error = engine.reset_component(&scene, 0).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("z-numbered"));
        assert!(error.message.contains("exceeds 64 sound cue requests"));
        scene
            .sources
            .insert("numbered-cue".into(), numbered_source(54));
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert!(runtime.audio_batch().is_none());
        engine.step(&mut runtime).unwrap();
        let committed = runtime.audio_batch().unwrap().clone();
        assert_eq!(committed.tick, 1);
        assert_eq!(committed.cues.len(), 64);
        for (range, binding, asset, gain) in [
            (0..5, "left-script", "near", 0.25),
            (5..10, "right-script", "far", 0.75),
            (10..64, "z-numbered", "other", 0.5),
        ] {
            assert!(committed.cues[range]
                .iter()
                .all(|cue| cue.binding_id == binding
                    && cue.property_name == "confirm"
                    && cue.asset_id == asset
                    && cue.gain == gain));
        }
        let input = |held, released| {
            ActionFrame(BTreeMap::from([(
                "slide".into(),
                ActionValue::Button(ButtonState {
                    held,
                    pressed: false,
                    released,
                }),
            )]))
        };
        let error = engine
            .step_with_input(&mut runtime, &input(true, false))
            .unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("z-numbered"));
        assert!(error.message.contains("exceeds 64 sound cue requests"));
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("left"), Some([1.0, 0.0, 0.0]));
        assert_eq!(runtime.audio_batch(), Some(&committed));

        let replacement = |count| {
            file_script(&format!(
                r#"
            return {{ on_start = function(transform, props, host)
                for i = 1, {count} do host.play_sound("confirm") end
            end }}
        "#
            ))
        };
        let error = engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement(33))
            .unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("right-script"));
        assert!(error.message.contains("exceeds 64 sound cue requests"));
        assert_eq!(runtime.audio_batch(), Some(&committed));
        assert!(engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement(32))
            .unwrap());
        assert_eq!(runtime.audio_batch(), Some(&committed));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.audio_batch().unwrap().cues.len(), 54);
        engine
            .step_with_input(&mut runtime, &input(false, true))
            .unwrap();
        assert!(runtime.audio_batch().is_none());
    }

    #[test]
    fn persistent_positional_sound_uses_the_final_topology_frame() {
        use rot_scene::{PropertyValue, SoundPlayback, SoundRef};
        let mut scene = shared_module_scene(
            r#"
            return { on_update = function(transform, props, dt, host)
                host.play_sound("confirm")
                local stage = host.find("stage")
                local pose = stage.transform
                pose.translation[1] = 6
                stage:set_transform(pose)
                local camera = host.find("camera")
                local pose = camera.transform
                pose.translation[1] = 2
                camera:set_transform(pose)
                local template = host.find("template")
                host.spawn(template, template.transform)
            end }
        "#,
        );
        scene.objects.truncate(1);
        scene.objects[0].parent = Some("stage".into());
        scene.objects[0].transform.translation[2] = -3.0;
        let Component::Script { binding, .. } = &mut scene.objects[0].components[0].kind else {
            unreachable!()
        };
        binding.properties.insert(
            "confirm".into(),
            PropertyValue::SoundRef(SoundRef {
                asset_id: Some("beacon-cue".into()),
                gain: 0.8,
                playback: SoundPlayback::Positional { range: 10.0 },
            }),
        );
        add_test_object(&mut scene, "stage", None, Vec::new());
        scene.objects.last_mut().unwrap().transform.translation[0] = -4.0;
        add_test_object(
            &mut scene,
            "camera",
            None,
            vec![ComponentInstance {
                id: "game-view".into(),
                enabled: true,
                kind: Component::Camera {
                    priority: 0,
                    output: None,
                    view: CameraView::transform_perspective(60.0),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }],
        );
        scene.gameplay_camera = Some("game-view".into());
        add_test_object(&mut scene, "template", None, Vec::new());
        scene.objects.last_mut().unwrap().enabled = false;
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert!(runtime.audio_batch().is_none());
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("rot-spawn-1-o0"), Some([0.0; 3]));
        let batch = runtime.audio_batch().unwrap();
        assert_eq!(batch.cues.len(), 1);
        let cue = &batch.cues[0];
        assert_eq!(cue.asset_id, "beacon-cue");
        assert!((cue.gain - 0.4).abs() < 1e-6);
        assert!((cue.pan.unwrap() - 0.8).abs() < 1e-6);
    }

    #[test]
    fn persistent_and_numbered_queries_share_one_world_and_budget() {
        use super::super::{QueryResult, SPATIAL_HOST_API_VERSION};
        use rot_scene::input::ButtonState;
        let mut scene = shared_module_scene(
            r#"
            local probe, wall, sensor, sweep, overlap, ticks
            return {
                on_start = function(transform, props, host)
                    probe = host.find("probe")
                    wall = host.find("wall")
                    sensor = host.find("sensor")
                    sweep, overlap = host.sweep, host.overlap
                    ticks = 0
                    if not overlap(probe, {5, 0, 0}, sensor).overlapping then
                        transform.scale[1] = 0
                    end
                end,
                on_update = function(transform, props, dt, host)
                    ticks = ticks + 1
                    local pose = wall.transform
                    pose.translation[1] = ticks * 10
                    wall:set_transform(pose)
                    local hit = overlap(probe, {5, 0, 0}, sensor)
                    if hit.probe_id ~= "probe" or hit.sensor_id ~= "sensor" or hit.position[1] ~= 5
                        or not hit.overlapping or hit.signed_distance >= 0 then
                        transform.scale[1] = 0
                    end
                    for i = 1, 15 do
                        local result = sweep(probe, {4, 0, 0})
                        if ticks == 1 and (result.outcome ~= "blocked" or result.target_id ~= "wall")
                            or ticks == 2 and (result.outcome ~= "clear" or result.target_id ~= nil) then
                            transform.scale[1] = 0
                        end
                    end
                    transform.translation[1] = ticks
                end,
            }
        "#,
        );
        let numbered = &mut scene.objects[1].components[0];
        numbered.id = "z-numbered".into();
        let Component::Script { binding, .. } = &mut numbered.kind else {
            unreachable!()
        };
        binding.source_id = "numbered-queries".into();
        scene.sources.insert(
            "numbered-queries".into(),
            script_source(
                r#"
            return { update = function(transform, props, dt, host)
                local button = host.button("slide")
                if dt > 0 and button.held then
                    for i = 1, (button.pressed and 16 or 17) do
                        host.sweep("probe", {4, 0, 0})
                    end
                end
                return transform
            end }
        "#,
                SPATIAL_HOST_API_VERSION,
            ),
        );
        add_test_object(
            &mut scene,
            "probe",
            None,
            vec![test_collider(
                "probe-ball",
                ColliderRole::Blocker,
                ColliderShape::Sphere { radius: 0.25 },
            )],
        );
        for (id, role, x) in [
            ("wall", ColliderRole::Blocker, 2.0),
            ("sensor", ColliderRole::Sensor, 5.0),
        ] {
            add_test_object(
                &mut scene,
                id,
                None,
                vec![test_collider(
                    &format!("{id}-box"),
                    role,
                    ColliderShape::Box {
                        half_extents: [0.25, 0.5, 0.5],
                    },
                )],
            );
            scene.objects.last_mut().unwrap().transform.translation[0] = x;
        }
        let builds = super::super::spatial_host::component_world_builds;
        let initial_builds = builds();
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 7).unwrap();
        assert_eq!(builds(), initial_builds + 1);
        assert!(runtime.query_observations().is_empty());
        let held = |pressed| {
            ActionFrame(BTreeMap::from([(
                "slide".into(),
                ActionValue::Button(ButtonState {
                    held: true,
                    pressed,
                    released: false,
                }),
            )]))
        };
        engine.step_with_input(&mut runtime, &held(true)).unwrap();
        assert_eq!(builds(), initial_builds + 2);
        assert_eq!(runtime.object_translation("wall"), Some([10.0, 0.0, 0.0]));
        let committed = runtime.query_observations().to_vec();
        assert_eq!(committed.len(), 32);
        assert!(
            matches!(&committed[0].query, QueryResult::Overlap { result } if result.overlapping)
        );
        assert!(committed.iter().enumerate().all(|(index, entry)| {
            entry.scene_revision == 7 && entry.snapshot_tick == 0
                && entry.binding_id == if index < 16 { "left-script" } else { "z-numbered" }
                && (index == 0 || matches!(&entry.query, QueryResult::Sweep { result, .. } if result.target_id.as_deref() == Some("wall")))
        }));

        let error = engine
            .step_with_input(&mut runtime, &held(false))
            .unwrap_err();
        assert_eq!(error.code, DiagnosticCode::QueryLimit);
        assert_eq!(error.binding_id.as_deref(), Some("z-numbered"));
        assert_eq!(builds(), initial_builds + 3);
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("left"), Some([1.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("wall"), Some([10.0, 0.0, 0.0]));
        assert_eq!(runtime.query_observations(), committed);

        let replacement = file_script(
            r#"
            local result
            return {
                on_start = function(transform, props, host)
                    result = host.sweep(host.find("probe"), {4, 0, 0})
                    if result.outcome ~= "clear" then transform.scale[1] = 0 end
                end,
                on_update = function(transform)
                    transform.translation[2] = result.suggested_translation[1]
                end,
            }
        "#,
        );
        assert!(engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement)
            .unwrap());
        assert_eq!(builds(), initial_builds + 4);
        assert_eq!(runtime.query_observations(), committed);
        engine.step(&mut runtime).unwrap();
        assert_eq!(builds(), initial_builds + 4);
        assert!(runtime.query_observations().is_empty());
        assert_eq!(runtime.object_translation("left"), Some([1.0, 4.0, 0.0]));
    }

    #[test]
    fn query_handles_follow_committed_population_across_spawn_and_destroy() {
        let start = super::super::spatial_host::component_world_builds();
        let mut scene = shared_module_scene(
            r#"
            local probe
            return {
                on_start = function(transform, props, host)
                    local template = host.find("template")
                    probe = host.spawn(template, template.transform)
                end,
                on_update = function(transform, props, dt, host)
                    if probe.transform ~= nil then host.destroy(probe) end
                    local hit = host.sweep(probe, {0, 0, 0})
                    if hit.outcome ~= "clear" then transform.scale[1] = 0 end
                end,
            }
        "#,
        );
        scene.objects.truncate(1);
        add_test_object(
            &mut scene,
            "template",
            None,
            vec![test_collider(
                "probe-template",
                ColliderRole::Blocker,
                ColliderShape::Sphere { radius: 0.25 },
            )],
        );
        scene.objects.last_mut().unwrap().enabled = false;
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut pending = scene.clone();
        pending.script_files.get_mut(GATE_FILE_ID).unwrap().text = r#"
            return { on_start = function(transform, props, host)
                local template = host.find("template")
                local probe = host.spawn(template, template.transform)
                host.sweep(probe, {0, 0, 0})
            end }
        "#
        .into();
        let error = engine.reset_component(&pending, 0).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("left-script"));
        assert!(error.message.contains("requires live Object handles"));
        assert_eq!(super::super::spatial_host::component_world_builds(), start);

        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("rot-spawn-1-o0"), None);
        assert!(matches!(&runtime.query_observations()[0].query,
            super::super::QueryResult::Sweep { probe_id, .. } if probe_id == "rot-spawn-1-o0"));
        assert_eq!(
            super::super::spatial_host::component_world_builds(),
            start + 1
        );
        let error = engine.step(&mut runtime).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("left-script"));
        assert!(error.message.contains("requires live Object handles"));
        assert_eq!(
            super::super::spatial_host::component_world_builds(),
            start + 1
        );
        assert_eq!(runtime.tick(), 1);
    }

    fn rendered_intensity(runtime: &Runtime, id: &str) -> f32 {
        runtime
            .draw_frame()
            .hierarchy()
            .unwrap()
            .lighting()
            .light(id)
            .unwrap()
            .intensity
    }

    #[test]
    fn spawned_subtrees_preserve_flags_and_surviving_handles_after_compaction() {
        let mut scene = shared_module_scene(
            r#"
            local first, second, first_light, second_light, child, ticks
            return {
                on_start = function(transform, props, host)
                    local template = host.find("template")
                    local pose = template.transform
                    pose.translation[1] = 4
                    first = host.spawn(template, pose, host.find("left"))
                    second = host.spawn(template, pose)
                    if first.transform ~= nil or first:component("Light") ~= nil
                        or host.find("rot-spawn-2-o0") ~= nil then
                        transform.scale[1] = 0
                    end
                    ticks = 0
                end,
                on_update = function(transform, props, dt, host)
                    ticks = ticks + 1
                    if ticks == 1 then
                        first_light = first:component("Light")
                        second_light = second:component("Light")
                        child = host.find("rot-spawn-3-o1")
                        local displaced = first.transform
                        displaced.translation[1] = 99
                        first:set_transform(displaced)
                        first_light:set_intensity(9)
                        second_light:set_intensity(5)
                        host.destroy(first)
                        host.destroy(first)
                    elseif ticks == 2 then
                        if first.transform ~= nil or first_light.intensity ~= nil
                            or second_light.intensity ~= 5 then
                            transform.scale[1] = 0
                        end
                        local pose = second.transform
                        pose.translation[1] = 6
                        second:set_transform(pose)
                        second_light:set_intensity(7)
                        host.destroy(child)
                    else
                        if child.transform ~= nil then transform.scale[1] = 0 end
                        host.destroy(second)
                    end
                end,
            }
        "#,
        );
        scene.objects.truncate(1);
        add_test_object(
            &mut scene,
            "template",
            None,
            vec![
                test_light(
                    "template-light",
                    LightKind::Point {
                        range: 8.0,
                        shadow: Default::default(),
                    },
                ),
                ComponentInstance {
                    id: "template-collider".into(),
                    enabled: true,
                    kind: Component::Collider {
                        role: ColliderRole::Blocker,
                        offset: [0.0; 3],
                        shape: ColliderShape::Sphere { radius: 0.25 },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                },
            ],
        );
        scene.objects[1].enabled = false;
        let mesh = ComponentInstance {
            id: "rot-spawn-1-o0-c0".into(),
            enabled: true,
            kind: Component::MeshRenderer {
                geometry: Geometry::Cube,
                tint: [1.0; 4],
                material: None,
                lod_levels: Vec::new(),
                cross_fade: false,
                shapes: Default::default(),
                cast_shadows: Default::default(),
                is_static: false,
            },
        };
        add_test_object(&mut scene, "visible-child", Some("template"), vec![mesh]);
        add_test_object(&mut scene, "hidden-child", Some("template"), Vec::new());
        scene.objects[3].enabled = false;
        let original = scene.clone();
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let objects = &runtime.component_scene().unwrap().objects;
        let first = objects
            .iter()
            .find(|object| object.id == "rot-spawn-2-o0")
            .unwrap();
        assert_eq!(first.parent.as_deref(), Some("left"));
        assert_eq!(first.name, "template");
        assert!(first.enabled);
        assert!(
            !objects
                .iter()
                .find(|object| object.id == "rot-spawn-2-o2")
                .unwrap()
                .enabled
        );
        assert_eq!(runtime.draw_frame().scene().objects.len(), 2);
        assert_eq!(runtime.component_world.as_ref().unwrap().colliders.len(), 2);

        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("rot-spawn-2-o0"), None);
        assert_eq!(rendered_intensity(&runtime, "rot-spawn-3-o0-c0"), 5.0);
        assert_eq!(runtime.draw_frame().scene().objects.len(), 1);
        assert_eq!(runtime.component_world.as_ref().unwrap().colliders.len(), 1);
        assert!(!runtime
            .component_world
            .as_ref()
            .unwrap()
            .visual_overrides
            .lights
            .contains_key("rot-spawn-2-o0-c0"));
        engine.step(&mut runtime).unwrap();
        assert_eq!(
            runtime.object_translation("rot-spawn-3-o0"),
            Some([6.0, 0.0, 0.0])
        );
        assert_eq!(runtime.object_translation("rot-spawn-3-o1"), None);
        assert_eq!(rendered_intensity(&runtime, "rot-spawn-3-o0-c0"), 7.0);
        assert!(runtime.draw_frame().scene().objects.is_empty());
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.component_scene().unwrap(), &original);
        assert_eq!(scene, original);
    }

    #[test]
    fn failed_topology_and_reload_preview_do_not_publish_or_reuse_pending_ids() {
        let mut scene = shared_module_scene(
            r#"
            local template, root
            return {
                on_start = function(transform, props, host)
                    template = host.find("template")
                    root = host.spawn(template, template.transform)
                end,
                on_update = function(transform, props, dt, host)
                    host.spawn(template, template.transform, root)
                    host.destroy(root)
                    transform.translation[1] = 42
                end,
            }
        "#,
        );
        scene.objects.truncate(1);
        add_test_object(&mut scene, "template", None, Vec::new());
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let frame = runtime.draw_frame().clone();
        let world = runtime.component_world.as_ref().unwrap().scene.clone();
        let error = engine.step(&mut runtime).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("left-script"));
        assert!(error.message.contains("cannot spawn under removed parent"));
        assert_eq!(runtime.tick(), 0);
        assert_eq!(runtime.object_translation("left"), Some([0.0; 3]));
        let replacement = file_script(
            r#"
            local template, trial, canceled, tick
            return {
                on_start = function(transform, props, host)
                    template = host.find("template")
                    trial = host.spawn(template, template.transform)
                    host.destroy(host.find("rot-spawn-1-o0"))
                    tick = 0
                end,
                on_update = function(transform, props, dt, host)
                    tick = tick + 1
                    if trial.transform ~= nil then transform.scale[1] = 0 end
                    if tick == 1 then
                        canceled = host.spawn(template, template.transform)
                        host.destroy(canceled)
                        host.destroy(canceled)
                    else
                        if canceled.transform ~= nil then transform.scale[1] = 0 end
                        local root = host.spawn(template, template.transform)
                        host.spawn(template, template.transform, root)
                    end
                end,
            }
        "#,
        );
        assert!(engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement)
            .unwrap());
        engine.step(&mut runtime).unwrap();
        assert!(Arc::ptr_eq(
            &world,
            &runtime.component_world.as_ref().unwrap().scene
        ));
        assert!(Arc::ptr_eq(
            frame.hierarchy().unwrap(),
            runtime.draw_frame().hierarchy().unwrap()
        ));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("rot-spawn-1-o0"), Some([0.0; 3]));
        for sequence in 2..=4 {
            assert_eq!(
                runtime.object_translation(&format!("rot-spawn-{sequence}-o0")),
                None
            );
        }
        let spawned_child = runtime
            .component_scene()
            .unwrap()
            .objects
            .iter()
            .find(|object| object.id == "rot-spawn-6-o0")
            .unwrap();
        assert_eq!(spawned_child.parent.as_deref(), Some("rot-spawn-5-o0"));

        let invalid = file_script(
            r#"
            return { on_start = function(transform, props, host)
                local template = host.find("template")
                local root = host.find("rot-spawn-1-o0")
                host.spawn(template, template.transform, root)
                host.destroy(root)
            end }
        "#,
        );
        let expected = super::super::source_hash(&invalid.text);
        let error = engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, invalid)
            .unwrap_err();
        assert_eq!(error.source_hash.as_deref(), Some(expected.as_str()));
        assert!(error.message.starts_with("Scripts/gate.lua:"));
        assert_eq!(runtime.object_translation("rot-spawn-1-o0"), Some([0.0; 3]));
    }

    #[test]
    fn light_only_commits_share_geometry_and_survive_transform_rebuilds() {
        let mut scene = shared_module_scene(
            r#"
            local lamp, point, ticks
            return {
                on_start = function(transform, props, host)
                    lamp = host.find("lamp")
                    point = lamp:component("Light")
                    ticks = 0
                    point:set_intensity(2)
                    lamp:component("Light", "a-spot"):set_intensity(3)
                    lamp:component("Light", "sun"):set_intensity(4)
                    if host.find("left"):component("Light", "point") ~= nil
                        or lamp:component("Light", "missing") ~= nil
                        or lamp:component("light", "point") ~= nil then
                        transform.translation[3] = 99
                    end
                end,
                on_update = function()
                    ticks = ticks + 1
                    if ticks <= 2 then
                        point:set_intensity(6)
                    else
                        local pose = lamp.transform
                        pose.translation[1] = ticks
                        lamp:set_transform(pose)
                        if ticks == 4 then point:set_intensity(8) end
                    end
                end,
            }
            "#,
        );
        scene.objects.truncate(1);
        add_test_object(
            &mut scene,
            "lamp",
            None,
            vec![
                test_light(
                    "point",
                    LightKind::Point {
                        range: 8.0,
                        shadow: Default::default(),
                    },
                ),
                test_light(
                    "a-spot",
                    LightKind::Spot {
                        range: 8.0,
                        inner_degrees: 15.0,
                        outer_degrees: 30.0,
                        shadow: Default::default(),
                    },
                ),
                test_light(
                    "sun",
                    LightKind::Directional {
                        shadow: Default::default(),
                    },
                ),
                ComponentInstance {
                    id: "lamp-mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.0; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
            ],
        );
        add_test_object(
            &mut scene,
            "camera",
            None,
            vec![ComponentInstance {
                id: "camera-view".into(),
                enabled: true,
                kind: Component::Camera {
                    priority: 0,
                    output: None,
                    view: CameraView::transform_perspective(50.0),
                    post_processing: Default::default(),
                    hidden_layers: 0,
                },
            }],
        );
        scene.gameplay_camera = Some("camera-view".into());
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([0.0; 3]));
        assert_eq!(rendered_intensity(&runtime, "point"), 2.0);
        assert_eq!(rendered_intensity(&runtime, "a-spot"), 3.0);
        assert_eq!(rendered_intensity(&runtime, "sun"), 4.0);
        let initial_frame = runtime.draw_frame().clone();
        let world_buffer = runtime.world_matrices().unwrap().as_ptr();
        engine.step(&mut runtime).unwrap();
        assert_eq!(rendered_intensity(&runtime, "point"), 6.0);
        assert_eq!(
            initial_frame
                .hierarchy()
                .unwrap()
                .lighting()
                .light("point")
                .unwrap()
                .intensity,
            2.0
        );
        let lit = runtime.draw_frame().clone();
        assert!(Arc::ptr_eq(&initial_frame.snapshot(), &lit.snapshot()));
        assert_eq!(
            initial_frame.hierarchy().unwrap().matrices().as_ptr(),
            lit.hierarchy().unwrap().matrices().as_ptr()
        );
        assert_eq!(world_buffer, runtime.world_matrices().unwrap().as_ptr());
        assert!(lit.transform_camera().is_some());
        assert_eq!(initial_frame.transform_camera(), lit.transform_camera());
        engine.step(&mut runtime).unwrap();
        assert!(Arc::ptr_eq(
            lit.hierarchy().unwrap(),
            runtime.draw_frame().hierarchy().unwrap()
        ));

        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("lamp"), Some([3.0, 0.0, 0.0]));
        assert_eq!(rendered_intensity(&runtime, "point"), 6.0);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("lamp"), Some([4.0, 0.0, 0.0]));
        assert_eq!(rendered_intensity(&runtime, "point"), 8.0);
        let updated = runtime.updated_component_scene().unwrap();
        let mut bytes = Vec::new();
        updated.write_json(&mut bytes).unwrap();
        let wire: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            wire["scene"]["objects"][1]["components"][0]["intensity"],
            8.0
        );

        let replacement = file_script(
            r#"
            local light
            return {
                on_start = function(transform, props, host)
                    light = host.find("lamp"):component("Light")
                    light:set_intensity(12)
                end,
                on_update = function() light:set_intensity(0.25) end,
            }
        "#,
        );
        assert!(engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement)
            .unwrap());
        assert_eq!(rendered_intensity(&runtime, "point"), 8.0);
        assert_eq!(runtime.tick(), 4);
        engine.step(&mut runtime).unwrap();
        assert_eq!(rendered_intensity(&runtime, "point"), 0.25);
        assert!(!runtime
            .component_world
            .as_ref()
            .unwrap()
            .visual_overrides
            .lights
            .contains_key("point"));
    }

    #[test]
    fn light_writes_follow_callback_order_and_roll_back_with_transforms() {
        let mut scene = shared_module_scene(
            r#"
            local lamp, light, ticks
            return {
                on_start = function(transform, props, host)
                    lamp = host.find("lamp")
                    light = lamp:component("Light", "point")
                    ticks = 0
                    if props.speed == 1 then
                        light:set_intensity(2)
                    else
                        transform.translation[3] = light.intensity
                        light:set_intensity(3)
                    end
                end,
                on_update = function(transform, props)
                    ticks = ticks + 1
                    if props.speed == 1 then
                        light:set_intensity(5)
                        if ticks == 3 then
                            local pose = lamp.transform
                            pose.translation[1] = 4
                            lamp:set_transform(pose)
                        end
                    else
                        transform.translation[2] = light.intensity
                        if ticks == 1 then
                            light:set_intensity(light.intensity)
                        elseif ticks == 2 then
                            light:set_intensity(6)
                        else
                            light:set_intensity(16.00000001)
                        end
                    end
                end,
            }
            "#,
        );
        scene.objects.swap(0, 1);
        add_test_object(
            &mut scene,
            "lamp",
            None,
            vec![test_light(
                "point",
                LightKind::Point {
                    range: 8.0,
                    shadow: Default::default(),
                },
            )],
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(rendered_intensity(&runtime, "point"), 3.0);
        assert_eq!(runtime.object_translation("right"), Some([0.0, 0.0, 0.25]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(rendered_intensity(&runtime, "point"), 3.0);
        assert_eq!(runtime.object_translation("right"), Some([0.0, 3.0, 0.25]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(rendered_intensity(&runtime, "point"), 6.0);

        let last_frame = runtime.draw_frame().clone();
        let error = engine.step(&mut runtime).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("right-script"));
        assert!(error.line.is_some());
        assert!(error
            .message
            .contains("light intensity must be finite in 0..=16"));
        assert_eq!(runtime.tick(), 2);
        assert_eq!(runtime.object_translation("lamp"), Some([0.0; 3]));
        assert_eq!(runtime.object_translation("right"), Some([0.0, 3.0, 0.25]));
        assert_eq!(rendered_intensity(&runtime, "point"), 6.0);
        assert!(Arc::ptr_eq(
            last_frame.hierarchy().unwrap(),
            runtime.draw_frame().hierarchy().unwrap()
        ));
    }

    #[test]
    fn explicit_transform_writes_merge_in_script_order_from_committed_reads() {
        let mut scene = shared_module_scene(
            r#"
            local target, owner, ticks
            local function write_x(object, x)
                local pose = object.transform
                pose.translation[1] = x
                object:set_transform(pose)
            end
            return {
                on_start = function(transform, props, host)
                    target = host.find("target")
                    ticks = 0
                    if props.speed == 1 then
                        owner = host.find("left")
                        write_x(target, 2)
                        write_x(owner, 8)
                        transform.translation[1] = 7
                    else
                        transform.translation[2] = target.transform.translation[1]
                        write_x(target, 12)
                    end
                end,
                on_update = function(transform, props)
                    ticks = ticks + 1
                    if props.speed == 1 then
                        write_x(owner, 8)
                        write_x(owner, 9)
                        write_x(target, 30)
                    else
                        local committed = target.transform
                        transform.translation[2] = committed.translation[1]
                        if ticks == 1 then
                            target:set_transform(committed)
                        else
                            write_x(target, 40)
                        end
                    end
                end,
            }
        "#,
        );
        scene.objects.swap(0, 1);
        add_test_object(&mut scene, "target", None, Vec::new());
        add_test_object(
            &mut scene,
            "child",
            Some("target"),
            vec![ComponentInstance {
                id: "child-mesh".into(),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.0; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        );
        let rendered_x = |runtime: &Runtime| {
            runtime.draw_frame().hierarchy().unwrap().matrices()[0]
                .w_axis
                .x
        };
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([7.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([0.0, 0.0, 0.0]));
        assert_eq!(rendered_x(&runtime), 12.0);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("left"), Some([9.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([0.0, 12.0, 0.0]));
        assert_eq!(rendered_x(&runtime), 12.0);
        engine.step(&mut runtime).unwrap();
        assert_eq!(rendered_x(&runtime), 40.0);
    }

    #[test]
    fn later_script_fault_rolls_back_explicit_transforms_and_reload_leaves_pose_committed() {
        let mut scene = shared_module_scene(
            r#"
            return { on_update = function(transform, props, dt, host)
                local panel = host.find("panel")
                local pose = panel.transform
                pose.translation[1] = 30
                if props.speed == 2 then
                    pose.scale[1] = 0
                end
                panel:set_transform(pose)
            end }
        "#,
        );
        add_test_object(
            &mut scene,
            "panel",
            None,
            vec![ComponentInstance {
                id: "panel-collider".into(),
                enabled: true,
                kind: Component::Collider {
                    role: ColliderRole::Blocker,
                    shape: ColliderShape::Sphere { radius: 0.25 },
                    offset: [0.0; 3],
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            }],
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let error = engine.step(&mut runtime).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("right-script"));
        assert_eq!(error.phase, Phase::Update);
        assert!(error.line.is_some());
        assert_eq!(runtime.tick(), 0);
        assert_eq!(runtime.object_translation("panel"), Some([0.0, 0.0, 0.0]));
        assert!(engine
            .reload_component_file(
                &mut runtime,
                GATE_FILE_ID,
                file_script(
                    r#"
                    local panel
                    return {
                        on_start = function(transform, props, host)
                            panel = host.find("panel")
                            local pose = panel.transform
                            pose.translation[1] = 80
                            panel:set_transform(pose)
                        end,
                        on_update = function(transform, props)
                            local pose = panel.transform
                            pose.translation[1] = pose.translation[1] + props.speed
                            panel:set_transform(pose)
                        end,
                    }
                    "#,
                ),
            )
            .unwrap());
        assert_eq!(runtime.tick(), 0);
        assert_eq!(runtime.object_translation("panel"), Some([0.0, 0.0, 0.0]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("panel"), Some([2.0, 0.0, 0.0]));

        let error = engine
            .reload_component_file(
                &mut runtime,
                GATE_FILE_ID,
                file_script(
                    r#"
                    return { on_start = function(transform, props, host)
                        local panel = host.find("panel")
                        local pose = panel.transform
                        pose.scale[1] = 2
                        panel:set_transform(pose)
                    end }
                    "#,
                ),
            )
            .unwrap_err();
        assert_eq!(error.phase, Phase::Commit);
        assert!(error.message.contains("panel collider"));
        assert_eq!(runtime.object_translation("panel"), Some([2.0, 0.0, 0.0]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("panel"), Some([4.0, 0.0, 0.0]));
    }

    #[test]
    fn transform_setter_respects_animator_and_kinematic_ownership() {
        use rot_scene::input::ButtonState;
        let mut scene = shared_module_scene("return { on_update = function() end }");
        scene.sources.insert(
            "controller".into(),
            script_source(
                "return { update = function(transform) return { transform = transform } end }",
                KINEMATIC_HOST_API_VERSION,
            ),
        );
        let collider = |id: &str, role, shape| ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::Collider {
                role,
                shape,
                offset: [0.0; 3],
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        };
        let box_shape = ColliderShape::Box {
            half_extents: [0.5; 3],
        };
        add_test_object(
            &mut scene,
            "actor",
            None,
            vec![
                collider(
                    "actor-collider",
                    ColliderRole::Blocker,
                    ColliderShape::Sphere { radius: 0.25 },
                ),
                ComponentInstance {
                    id: "kinematic-script".into(),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: None,
                        movement: Default::default(),
                        binding: BehaviorBinding {
                            source_id: "controller".into(),
                            target: BindingTarget::Object("actor".into()),
                            enabled: true,
                            properties: BTreeMap::from([(
                                "checkpoint".into(),
                                rot_scene::PropertyValue::SensorRef("sensor".into()),
                            )]),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                },
            ],
        );
        add_test_object(&mut scene, "wall-parent", None, Vec::new());
        add_test_object(
            &mut scene,
            "wall",
            Some("wall-parent"),
            vec![collider("wall-collider", ColliderRole::Blocker, box_shape)],
        );
        add_test_object(
            &mut scene,
            "sensor",
            None,
            vec![collider("sensor-collider", ColliderRole::Sensor, box_shape)],
        );
        add_test_object(
            &mut scene,
            "rig",
            None,
            vec![ComponentInstance {
                id: "animator".into(),
                enabled: true,
                kind: Component::Animator {
                    binding: AnimationBinding {
                        clip: "lift".into(),
                        looping: false,
                        targets: BTreeMap::from([("Panel".into(), "animated".into())]),
                    },
                    start_playback: AnimatorStart::OnButtonPress {
                        action_id: "slide".into(),
                    },
                    playback_speed: 1.0,
                    state_machine: None,
                    root_motion: None,
                },
            }],
        );
        add_test_object(&mut scene, "animated", Some("rig"), Vec::new());
        let clip = Clip::decode(
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {"node":"Panel","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,0.0,0.0],[1.0,0.0,0.0]]}]}"#,
        ).unwrap();
        let mut engine = Engine::new(Limits::default()).unwrap();
        engine.set_clips(BTreeMap::from([("lift".into(), Arc::new(clip))]));
        for (target, protected_by, play_clip) in [
            ("animated", "Animator", false),
            ("animated", "Animator", true),
            ("actor", "kinematic actor", false),
            ("wall", "blocker", false),
            ("wall-parent", "blocker", false),
            ("sensor", "sensor", false),
        ] {
            scene.script_files.get_mut(GATE_FILE_ID).unwrap().text = format!(
                r#"
                local ticks = 0
                return {{ on_update = function(transform, props, dt, host)
                    local object = host.find("{target}")
                    local pose = object.transform
                    ticks = ticks + 1
                    if ticks == 3 then pose.translation[1] = pose.translation[1] + 1 end
                    object:set_transform(pose)
                end }}
                "#,
            );
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            let input = if play_clip {
                ActionFrame(BTreeMap::from([(
                    "slide".into(),
                    ActionValue::Button(ButtonState {
                        held: true,
                        pressed: true,
                        released: false,
                    }),
                )]))
            } else {
                ActionFrame::default()
            };
            engine.step_with_input(&mut runtime, &input).unwrap();
            engine.step(&mut runtime).unwrap();
            let committed = runtime.object_translation(target).unwrap();
            assert_eq!(committed[0] > 0.0, play_clip);
            let error = engine.step(&mut runtime).unwrap_err();
            assert_eq!(error.binding_id.as_deref(), Some("left-script"));
            assert!(error.line.is_some());
            assert!(error.message.contains(protected_by), "{error}");
            assert_eq!(runtime.tick(), 2);
            assert_eq!(runtime.object_translation(target), Some(committed));
        }
    }

    #[test]
    fn invalid_reload_retains_live_modules_and_failed_tick_can_be_repaired() {
        let scene = shared_module_scene(
            r#"
            local updates = 0
            return { on_update = function(transform, props)
                updates = updates + 1
                if updates == 3 and props.speed == 2 then
                    transform.scale[1] = 0
                end
                transform.translation[1] = updates
            end }
        "#,
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        let error = engine
            .reload_component_file(
                &mut runtime,
                GATE_FILE_ID,
                file_script("return {\n    on_update = function(\n}"),
            )
            .unwrap_err();
        assert_eq!(error.code, DiagnosticCode::Compile);
        assert_eq!(error.line, Some(3));
        assert!(error.message.contains("Scripts/gate.lua:3"));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 2);
        assert_eq!(runtime.object_translation("left"), Some([2.0, 0.0, 0.0]));

        let error = engine.step(&mut runtime).unwrap_err();
        assert_eq!(error.binding_id.as_deref(), Some("right-script"));
        assert_eq!(runtime.tick(), 2);
        assert_eq!(runtime.object_translation("left"), Some([2.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([2.0, 0.0, 0.0]));
        assert_eq!(engine.step(&mut runtime).unwrap_err().phase, Phase::Setup);

        let mut replacement = file_script(
            r#"
            local start
            return {
                on_start = function(transform)
                    start = transform.translation[1]
                    transform.translation[2] = 100
                end,
                on_update = function(transform, props)
                    transform.translation[1] = start + props.speed
                end
            }
        "#,
        );
        let wrong_asset = ScriptFile {
            asset_id: "other-file".into(),
            ..replacement.clone()
        };
        let error = engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, wrong_asset)
            .unwrap_err();
        assert!(error.message.contains("captured project asset"));
        replacement.path = "Assets/renamed gate.lua".into();
        assert!(engine
            .reload_component_file(&mut runtime, GATE_FILE_ID, replacement)
            .unwrap());
        assert_eq!(runtime.tick(), 2);
        assert_eq!(runtime.object_translation("left"), Some([2.0, 0.0, 0.0]));
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 3);
        assert_eq!(runtime.object_translation("left"), Some([3.0, 0.0, 0.0]));
        assert_eq!(runtime.object_translation("right"), Some([4.0, 0.0, 0.0]));
    }

    #[test]
    fn dynamic_hierarchy_with_renderable_parent_spot_and_camera_updates_together() {
        let mut scene = base_scene("parent_motion");
        scene.sources.insert(
            "move_src".into(),
            script_source(
                r#"return {update = function(obj, props, dt)
                    obj.translation[1] = obj.translation[1] + 2.0 * dt
                    return obj
                end}"#,
                1,
            ),
        );
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "parent".into(),
            name: "Parent".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                ComponentInstance {
                    id: "parent-mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "parent-script".into(),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: None,
                        movement: Default::default(),
                        binding: BehaviorBinding {
                            source_id: "move_src".into(),
                            target: BindingTarget::Object("parent".into()),
                            enabled: true,
                            properties: BTreeMap::new(),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                },
            ],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "child".into(),
            name: "Child".into(),
            enabled: true,
            parent: Some("parent".into()),
            transform: Transform {
                translation: [0., 3., 0.],
                ..Default::default()
            },
            components: vec![
                ComponentInstance {
                    id: "child-mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [0.5, 0.5, 1., 1.],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "child-spot".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: [1.; 3],
                        intensity: 1.0,
                        kind: LightKind::Spot {
                            range: 10.0,
                            inner_degrees: 15.0,
                            outer_degrees: 30.0,
                            shadow: Default::default(),
                        },
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                },
                ComponentInstance {
                    id: "child-cam".into(),
                    enabled: true,
                    kind: Component::Camera {
                        priority: 0,
                        output: None,
                        view: CameraView::transform_perspective(45.0),
                        post_processing: Default::default(),
                        hidden_layers: 0,
                    },
                },
            ],
        });
        scene.gameplay_camera = Some("child-cam".into());

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 7).unwrap();
        assert!(!runtime.is_static_component());
        assert!(runtime.draw_frame().is_component_frame());
        assert_eq!(runtime.draw_frame().scene().objects.len(), 2);
        engine.step(&mut runtime).unwrap();
        let dt = Limits::default().fixed_dt as f32;
        assert!((runtime.object_translation("parent").unwrap()[0] - 2.0 * dt).abs() < 1e-6);
        let child_world = runtime.world_matrices().unwrap()[1].w_axis.truncate();
        assert!((child_world.x - f64::from(2.0 * dt)).abs() < 1e-5);
        assert!((child_world.y - 3.0).abs() < 1e-5);
        let spot_pos = runtime
            .draw_frame()
            .hierarchy()
            .unwrap()
            .lighting()
            .light("child-spot")
            .unwrap()
            .transform
            .translation;
        assert!((spot_pos[0] - 2.0 * dt).abs() < 1e-5);
        assert!((runtime.transform_camera().unwrap().eye[0] - 2.0 * dt).abs() < 1e-5);
    }

    #[test]
    fn disabled_subtree_hidden_renderer_and_disabled_animator_behave_correctly() {
        let mut scene = base_scene("disabled_items");
        scene.sources.insert(
            "noop".into(),
            script_source("return {update = function(obj) return obj end}", 1),
        );
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "active".into(),
            name: "Active".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                ComponentInstance {
                    id: "hidden-mesh".into(),
                    enabled: false,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "disabled-anim".into(),
                    enabled: false,
                    kind: Component::Animator {
                        binding: AnimationBinding {
                            clip: "missing-clip".into(),
                            looping: true,
                            targets: BTreeMap::from([("A".into(), "active_child".into())]),
                        },
                        start_playback: AnimatorStart::OnPlay {},
                        playback_speed: 1.0,
                        state_machine: None,
                        root_motion: None,
                    },
                },
                ComponentInstance {
                    id: "active-script".into(),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: None,
                        movement: Default::default(),
                        binding: BehaviorBinding {
                            source_id: "noop".into(),
                            target: BindingTarget::Object("active".into()),
                            enabled: true,
                            properties: BTreeMap::new(),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                },
            ],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "active_child".into(),
            name: "ActiveChild".into(),
            enabled: true,
            parent: Some("active".into()),
            transform: Transform::default(),
            components: vec![],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "off_parent".into(),
            name: "OffParent".into(),
            enabled: false,
            parent: None,
            transform: Transform::default(),
            components: vec![],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "off_child".into(),
            name: "OffChild".into(),
            enabled: true,
            parent: Some("off_parent".into()),
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "off-child-mesh".into(),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        });

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        // Both hidden-mesh (disabled component) and off-child-mesh (disabled ancestor) omitted.
        assert!(runtime.draw_frame().scene().objects.is_empty());
        // Disabled animator with missing clip did not prevent stepping.
        engine.step(&mut runtime).unwrap();
    }

    #[test]
    fn multiple_components_on_one_object_run_natively() {
        let mut scene = base_scene("multi_comp");
        scene.sources.insert(
            "move".into(),
            script_source(
                "return {update = function(obj) obj.translation[2] = obj.translation[2] + 0.5; return obj end}",
                1,
            ),
        );
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "combo".into(),
            name: "Combo".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                ComponentInstance {
                    id: "mesh-a".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "mesh-b".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [0.5, 0.5, 0.5, 1.],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "col-a".into(),
                    enabled: true,
                    kind: Component::Collider {
                        role: ColliderRole::Blocker,
                        offset: [0.; 3],
                        shape: ColliderShape::Sphere { radius: 0.5 },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                },
                ComponentInstance {
                    id: "col-b".into(),
                    enabled: true,
                    kind: Component::Collider {
                        role: ColliderRole::Sensor,
                        offset: [0., 1., 0.],
                        shape: ColliderShape::Box {
                            half_extents: [0.5; 3],
                        },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                },
                ComponentInstance {
                    id: "light-a".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: [1.; 3],
                        intensity: 0.5,
                        kind: LightKind::Point {
                            range: 5.0,
                            shadow: Default::default(),
                        },
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                },
                ComponentInstance {
                    id: "light-b".into(),
                    enabled: true,
                    kind: Component::Light {
                        color: [1., 0.5, 0.],
                        intensity: 0.5,
                        kind: LightKind::Point {
                            range: 5.0,
                            shadow: Default::default(),
                        },
                        affects_layers: rot_scene::AFFECTS_ALL_LAYERS,
                        cookie: None,
                        light_shafts: false,
                    },
                },
                ComponentInstance {
                    id: "script".into(),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: None,
                        movement: Default::default(),
                        binding: BehaviorBinding {
                            source_id: "move".into(),
                            target: BindingTarget::Object("combo".into()),
                            enabled: true,
                            properties: BTreeMap::new(),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                },
            ],
        });
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 1).unwrap();
        assert_eq!(runtime.draw_frame().scene().objects.len(), 2);
        assert_eq!(
            runtime.draw_frame().hierarchy().unwrap().matrices().len(),
            2
        );
        engine.step(&mut runtime).unwrap();
        let draw = runtime.draw_frame().hierarchy().unwrap();
        assert!(
            (draw
                .lighting()
                .light("light-a")
                .unwrap()
                .transform
                .translation[1]
                - 0.5)
                .abs()
                < 1e-6
        );
        assert!(
            (draw
                .lighting()
                .light("light-b")
                .unwrap()
                .transform
                .translation[1]
                - 0.5)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn over_256_objects_with_script_and_animator_and_play_check_pass() {
        let mut scene = base_scene("dense_dynamic");
        let clip = Clip::decode(
            br#"{"format":"rot-clip","version":1,"duration":1.0,"tracks":[
            {"node":"Arm","property":"translation","interpolation":"linear","times":[0.0,1.0],"values":[[0.0,0.0,0.0],[0.0,1.0,0.0]]}]}"#,
        )
        .unwrap();
        scene.sources.insert(
            "runner".into(),
            script_source(
                "return {update = function(obj) obj.translation[1] = obj.translation[1] + 1.0; return obj end}",
                1,
            ),
        );
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "rig".into(),
            name: "Rig".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "rig-anim".into(),
                enabled: true,
                kind: Component::Animator {
                    binding: AnimationBinding {
                        clip: "lift".into(),
                        looping: false,
                        targets: BTreeMap::from([("Arm".into(), "arm".into())]),
                    },
                    start_playback: AnimatorStart::OnPlay {},
                    playback_speed: 1.0,
                    state_machine: None,
                    root_motion: None,
                },
            }],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "arm".into(),
            name: "Arm".into(),
            enabled: true,
            parent: Some("rig".into()),
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "arm-mesh".into(),
                enabled: true,
                kind: Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cross_fade: false,
                    shapes: Default::default(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
            }],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "mover".into(),
            name: "Mover".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                ComponentInstance {
                    id: "mover-mesh".into(),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                },
                ComponentInstance {
                    id: "mover-script".into(),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: None,
                        movement: Default::default(),
                        binding: BehaviorBinding {
                            source_id: "runner".into(),
                            target: BindingTarget::Object("mover".into()),
                            enabled: true,
                            properties: BTreeMap::new(),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                },
            ],
        });
        for index in 0..397 {
            scene.objects.push(ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: format!("prop-{index}"),
                name: format!("Prop {index}"),
                enabled: true,
                parent: None,
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: format!("prop-mesh-{index}"),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                }],
            });
        }

        let mut engine = Engine::new(Limits::default()).unwrap();
        let clips = BTreeMap::from([("lift".into(), Arc::new(clip))]);
        engine.set_clips(clips.clone());
        let mut runtime = engine.reset_component(&scene, 1).unwrap();
        assert_eq!(runtime.draw_frame().scene().objects.len(), 399);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.object_translation("mover"), Some([1.0, 0.0, 0.0]));
        assert!(runtime.object_translation("arm").unwrap()[1] > 0.0);

        let identity = CheckIdentity::for_saved_scene(
            "1".repeat(64),
            &scene.actions,
            "2".repeat(64),
            crate::DEFAULT_FIXED_TICK.as_nanos() as u64,
        )
        .unwrap();
        let case = PlayCheck {
            format: play_check::FORMAT.into(),
            version: play_check::VERSION,
            name: "Component >256".into(),
            identity: identity.clone(),
            frames: vec![ActionFrame::default(); 3],
            expectations: vec![Expectation {
                select: Selection::Translation {
                    object_id: "mover".into(),
                },
                comparison: Comparison::Equals {
                    expected: rot_scene::StateValue::Vec3([3.0, 0.0, 0.0]),
                    tolerance: Some(1e-6),
                },
            }],
            scene_load: None,
        };
        let report = play_check::run_component(
            &scene,
            &case,
            identity,
            &clips,
            Arc::new(AtomicBool::new(false)),
        );
        assert_eq!(report.status, play_check::Status::Passed, "{report:?}");
    }

    #[test]
    fn quiet_5000_object_step_preserves_population_and_draw_frame_arcs() {
        let mut scene = base_scene("dense_static");
        scene.objects = (0..5_000)
            .map(|index| ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id: format!("node-{index}"),
                name: format!("Node {index}"),
                enabled: true,
                parent: (index > 0).then(|| "node-0".into()),
                transform: Transform::default(),
                components: vec![ComponentInstance {
                    id: format!("mesh-{index}"),
                    enabled: true,
                    kind: Component::MeshRenderer {
                        geometry: Geometry::Cube,
                        tint: [1.; 4],
                        material: None,
                        lod_levels: Vec::new(),
                        cross_fade: false,
                        shapes: Default::default(),
                        cast_shadows: Default::default(),
                        is_static: false,
                    },
                }],
            })
            .collect();

        scene.objects[0].components.push(test_collider(
            "quiet-probe",
            ColliderRole::Blocker,
            ColliderShape::Sphere { radius: 0.25 },
        ));
        let builds = super::super::spatial_host::component_world_builds;
        let initial_builds = builds();

        let mut engine = Engine::new(Limits::default()).unwrap();
        for has_script in [false, true] {
            if has_script {
                let mut quiet = shared_module_scene("return {on_update = function() end}");
                let mut component = quiet.objects[0].components.pop().unwrap();
                let Component::Script { binding, .. } = &mut component.kind else {
                    unreachable!("test file script")
                };
                binding.target = BindingTarget::Object("node-0".into());
                scene.objects[0].components.push(component);
                scene.script_files = quiet.script_files;
            }
            let mut runtime = engine.reset_component(&scene, 5).unwrap();
            assert_eq!(runtime.is_static_component(), !has_script);
            let initial_scene = runtime.draw_frame().snapshot();
            let initial_hierarchy = Arc::clone(runtime.draw_frame().hierarchy().unwrap());
            let world = runtime.component_world.as_ref().unwrap();
            let initial_population = Arc::clone(&world.scene);
            let initial_local = Arc::clone(&world.local_transforms);
            let initial_colliders = Arc::clone(&world.colliders);
            let initial_rotations = Arc::clone(&world.world_rotations);
            engine.step(&mut runtime).unwrap();
            let world = runtime.component_world.as_ref().unwrap();
            assert_eq!(runtime.tick(), 1);
            assert!(Arc::ptr_eq(&initial_population, &world.scene));
            assert!(Arc::ptr_eq(&initial_local, &world.local_transforms));
            assert!(Arc::ptr_eq(&initial_colliders, &world.colliders));
            assert!(Arc::ptr_eq(&initial_rotations, &world.world_rotations));
            assert_eq!(builds(), initial_builds);
            assert!(Arc::ptr_eq(
                &initial_scene,
                &runtime.draw_frame().snapshot()
            ));
            assert!(Arc::ptr_eq(
                &initial_hierarchy,
                runtime.draw_frame().hierarchy().unwrap()
            ));
        }
    }

    #[test]
    fn failed_component_step_rolls_back_transforms_state_and_tick() {
        let mut scene = base_scene("rollback");
        scene.sources.insert(
            "bad".into(),
            script_source(
                r#"return {update = function(obj)
                    if obj.translation[1] >= 1.0 then
                        return {translation = {1/0, 0, 0}, rotation = {0,0,0}, scale = {1,1,1}}
                    end
                    obj.translation[1] = obj.translation[1] + 1.0
                    return obj
                end}"#,
                1,
            ),
        );
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "mover".into(),
            name: "Mover".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![ComponentInstance {
                id: "mover-script".into(),
                enabled: true,
                kind: Component::Script {
                    source_kind: None,
                    movement: Default::default(),
                    binding: BehaviorBinding {
                        source_id: "bad".into(),
                        target: BindingTarget::Object("mover".into()),
                        enabled: true,
                        properties: BTreeMap::new(),
                        state_defaults: BTreeMap::new(),
                        commands: BTreeMap::new(),
                    },
                },
            }],
        });
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("mover"), Some([1.0, 0.0, 0.0]));
        let err = engine.step(&mut runtime).unwrap_err();
        assert_eq!(err.code, DiagnosticCode::InvalidOutput);
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("mover"), Some([1.0, 0.0, 0.0]));
    }

    fn persistent_kinematic_scene(script_text: &str) -> ComponentScene {
        use rot_scene::input::{ActionDefinition, ActionKind, InputKey};
        use rot_scene::PropertyValue;
        let mut scene = base_scene("kinematic-persistent");
        scene.actions.insert(
            "step_right".into(),
            ActionDefinition {
                set: None,
                interaction: None,
                processors: Default::default(),
                label: None,
                kind: ActionKind::Button {
                    keys: vec![InputKey::ArrowRight],
                    mouse_buttons: vec![],
                    gamepad_buttons: vec![],
                },
            },
        );
        scene
            .script_files
            .insert(GATE_FILE_ID.into(), file_script(script_text));
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "mover".into(),
            name: "KinematicMover".into(),
            enabled: true,
            parent: None,
            transform: Transform::default(),
            components: vec![
                ComponentInstance {
                    id: "mover-collider".into(),
                    enabled: true,
                    kind: Component::Collider {
                        role: ColliderRole::Blocker,
                        offset: [0.0; 3],
                        shape: ColliderShape::Sphere { radius: 0.5 },
                        friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                        bounciness: 0.0,
                        one_way: None,
                        material: None,
                    },
                },
                ComponentInstance {
                    id: "mover-script".into(),
                    enabled: true,
                    kind: Component::Script {
                        source_kind: None,
                        movement: ScriptMovement::KinematicSphere,
                        binding: BehaviorBinding {
                            source_id: GATE_FILE_ID.into(),
                            target: BindingTarget::Object("mover".into()),
                            enabled: true,
                            properties: BTreeMap::from([
                                ("checkpoint".into(), PropertyValue::SensorRef("zone".into())),
                                (
                                    "chime".into(),
                                    PropertyValue::SoundRef(rot_scene::SoundRef {
                                        asset_id: Some("chime-wav".into()),
                                        gain: 0.8,
                                        playback: Default::default(),
                                    }),
                                ),
                            ]),
                            state_defaults: BTreeMap::new(),
                            commands: BTreeMap::new(),
                        },
                    },
                },
            ],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "wall".into(),
            name: "BlockerWall".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [1.5, 0.0, 0.0],
                ..Transform::default()
            },
            components: vec![ComponentInstance {
                id: "wall-collider".into(),
                enabled: true,
                kind: Component::Collider {
                    role: ColliderRole::Blocker,
                    offset: [0.0; 3],
                    shape: ColliderShape::Box {
                        half_extents: [0.25, 1.0, 1.0],
                    },
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            }],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "zone".into(),
            name: "CheckpointZone".into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation: [1.0, 0.0, 0.0],
                ..Transform::default()
            },
            components: vec![ComponentInstance {
                id: "zone-collider".into(),
                enabled: true,
                kind: Component::Collider {
                    role: ColliderRole::Sensor,
                    offset: [0.0; 3],
                    shape: ColliderShape::Box {
                        half_extents: [0.3, 1.0, 1.0],
                    },
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            }],
        });
        scene.objects.push(ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "marker".into(),
            name: "MarkerTemplate".into(),
            enabled: false,
            parent: None,
            transform: Transform::default(),
            components: Vec::new(),
        });
        scene
    }

    #[test]
    fn persistent_kinematic_lua_moves_senses_plays_audio_and_exposes_object_identity() {
        let scene = persistent_kinematic_scene(
            r#"local ticks, marker_ref = 0, nil
local function check(ok)
    if not ok then local missing = nil; missing() end
end
return {
    on_start = function(o, props, host)
        local me = host.find("mover")
        check(me and me.id == "mover" and me.name == "KinematicMover")
        local template = host.find("MarkerTemplate")
        check(template and template.id == "marker" and template.name == "MarkerTemplate")
        marker_ref = host.spawn(template, template.transform)
        check(marker_ref ~= nil)
    end,
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local slide = host.move_and_slide({0.45, 0, 0})
        o.translation = slide.suggested_translation
        local hit = host.sensor_crossing("checkpoint")
        if hit.state == "entered" then
            host.play_sound("chime")
            if marker_ref then
                check(marker_ref.id ~= nil and marker_ref.name == "MarkerTemplate")
                host.destroy(marker_ref)
            end
        elseif ticks == 3 and marker_ref then
            check(marker_ref.id == nil and marker_ref.name == nil)
            local wall = host.find("wall")
            check(wall:component("Light") == nil)
        end
    end,
}"#,
        );

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        // Tick 0 spawned marker_ref, so total objects = 5.
        assert_eq!(runtime.component_scene().unwrap().objects.len(), 5);

        // Tick 1: mover reaches x = 0.45, overlapping zone [0.3..0.9] -> "entered", plays cue once, destroys marker.
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.component_scene().unwrap().objects.len(), 4);
        assert_eq!(runtime.object_translation("mover"), Some([0.45, 0.0, 0.0]));
        assert_eq!(
            runtime.audio_batch().unwrap().cues.len(),
            1,
            "entered sensor should emit one Sound Cue"
        );
        assert!(runtime.query_observations().iter().any(|obs| matches!(
            &obs.query,
            crate::spatial_host::QueryResult::SensorCrossing { state, .. } if *state == "entered"
        )));

        // Tick 2: mover stops just ahead of wall at x ~ 0.75 (inside zone [0.7..1.3]) -> "inside", no second audio cue.
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 2);
        let x2 = runtime.object_translation("mover").unwrap()[0];
        assert!(
            x2 > 0.7 && x2 <= 0.75,
            "expected mover near wall clearance <= 0.75, got {x2}"
        );
        assert!(runtime.query_observations().iter().any(|obs| matches!(
            &obs.query,
            crate::spatial_host::QueryResult::SensorCrossing { state, .. } if *state == "inside"
        )));
        assert!(runtime.audio_batch().is_none());

        // Tick 3: destroyed marker_ref.id and marker_ref.name are nil; local `ticks` counter preserved.
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 3);
    }

    #[test]
    fn persistent_kinematic_rejects_tampered_writes_and_supports_live_reload() {
        let mut scene = persistent_kinematic_scene(
            r#"return {
    on_update = function(o, props, dt, host)
        local slide = host.move_and_slide({0.2, 0, 0})
        o.translation = slide.suggested_translation
    end,
}"#,
        );
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 1);
        assert_eq!(runtime.object_translation("mover"), Some([0.2, 0.0, 0.0]));

        // Live reload replaces the persistent kinematic module and preserves pose and tick.
        let reloaded = engine
            .reload_component_file(
                &mut runtime,
                GATE_FILE_ID,
                file_script(
                    r#"local count = 0
return {
    on_start = function(o, props, host)
        if not (host.move_and_slide and host.sensor_crossing) then
            local missing = nil
            missing()
        end
    end,
    on_update = function(o, props, dt, host)
        count = count + 1
        local slide = host.move_and_slide({0.1, 0, 0})
        o.translation = slide.suggested_translation
        if count == 2 then
            o.translation[1] = 99.0 -- tamper without solver authorization
            host.play_sound("chime")
        end
    end,
}"#,
                ),
            )
            .unwrap();
        assert!(reloaded);
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 2);
        assert!((runtime.object_translation("mover").unwrap()[0] - 0.3).abs() < 1e-5);

        // Tampering on count==2 fails closed and preserves tick=2, translation=0.3, and zero audio.
        let err = engine.step(&mut runtime).unwrap_err();
        assert!(
            err.message.contains("exact move_and_slide translation"),
            "{}",
            err.message
        );
        assert_eq!(runtime.tick(), 2);
        assert!((runtime.object_translation("mover").unwrap()[0] - 0.3).abs() < 1e-5);
        assert!(runtime.audio_batch().is_none());

        // Broken reload (syntax/runtime) is rejected while keeping committed state intact, then clean reload recovers.
        let invalid = engine
            .reload_component_file(
                &mut runtime,
                GATE_FILE_ID,
                file_script("return { on_start = function(o) o.translation[1] = 5 end }"),
            )
            .unwrap_err();
        assert!(invalid.message.contains("exact move_and_slide translation"));
        assert_eq!(runtime.tick(), 2);

        scene.script_files.get_mut(GATE_FILE_ID).unwrap().text = r#"return {
    on_update = function(o, props, dt, host)
        host.move_and_slide({0, 0, 0})
        host.move_and_slide({0, 0, 0})
    end,
}"#
        .into();
        let mut rt_double = engine.reset_component(&scene, 0).unwrap();
        let err_double = engine.step(&mut rt_double).unwrap_err();
        assert!(err_double.message.contains("only one move_and_slide"));

        scene.script_files.get_mut(GATE_FILE_ID).unwrap().text = r#"return {
    on_update = function(o, props, dt, host)
        local p = o
        host.find("mover"):set_transform({translation={1,0,0}, rotation=p.rotation, scale=p.scale})
    end,
}"#
        .into();
        let mut rt_set = engine.reset_component(&scene, 0).unwrap();
        let err_set = engine.step(&mut rt_set).unwrap_err();
        assert!(err_set.message.contains("outside its controller"));
    }
}

#[path = "ui_tween.rs"]
mod ui_tween;
