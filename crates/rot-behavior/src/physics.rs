//! Rapier3D physics core, queries, events, joints, and character controller.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use glam::{DMat4, DQuat, DVec3, EulerRot};
use rapier3d_f64::control::{
    CharacterAutostep, CharacterCollision, CharacterLength, KinematicCharacterController,
};
use rapier3d_f64::dynamics::{
    CCDSolver, CoefficientCombineRule, FixedJointBuilder, GenericJoint, ImpulseJointHandle,
    ImpulseJointSet, IslandManager, JointAxis, LockedAxes, MultibodyJointSet,
    PrismaticJointBuilder, RevoluteJointBuilder, RigidBodyBuilder, RigidBodyHandle, RigidBodySet,
    SphericalJointBuilder, SpringJointBuilder,
};
use rapier3d_f64::geometry::{
    ColliderBuilder, ColliderHandle, ColliderSet, CollisionEvent, ContactPair, DefaultBroadPhase,
    Group, InteractionGroups, InteractionTestMode, NarrowPhase, Ray, SharedShape,
};
use rapier3d_f64::math::{Pose, Rotation, Vector};
use rapier3d_f64::parry::query::ShapeCastOptions;
use rapier3d_f64::parry::shape::Capsule;
use rapier3d_f64::parry::utils::PoseOpt;
use rapier3d_f64::pipeline::{
    ActiveEvents, ActiveHooks, CollisionPipeline, EventHandler, PhysicsPipeline, PhysicsWorld,
    QueryFilter, QueryPipeline,
};
use rapier3d_f64::prelude::{ActiveCollisionTypes, SoftBodySet, SoftBodyTearEvent};
use rot_assets::Mesh;
use rot_scene::component_scene::{
    Component, ComponentScene, Geometry, JointKind, ObjectHierarchy, ObjectNode,
};
use rot_scene::path_mesh::PlannedPathMesh;
use rot_scene::physics_material::{collider_surface, ColliderSurface, CombineRule};
use rot_scene::physics_settings::{LayerAssignment, PhysicsSettings};
use rot_scene::{ColliderRole, ResolvedShape, RigidBodyType, Transform};

use super::navigation::NavSolid;
use super::physics_debug::{Contact, Joint, Sensor, Shape as DebugShape, Snapshot};
use super::physics_mesh::{collider_mesh, cook_mesh, CookedShapes};
use super::spatial::{world_collider_transform, ComponentColliderSlot};
use super::{same_transform, CollisionMeshes, Diagnostic, DiagnosticCode, Phase};

const MAX_CONTACT_EVENTS_PER_STEP: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ContactEventKind {
    CollisionEnter,
    CollisionExit,
    TriggerEnter,
    TriggerExit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PhysicsContactEvent {
    pub(crate) owner_a: usize,
    pub(crate) owner_b: usize,
    pub(crate) kind: ContactEventKind,
    contact: Option<ContactDetails>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ContactDetails {
    pub(crate) point: [f64; 3],
    pub(crate) normal: [f64; 3],
    pub(crate) impulse: f64,
}

impl PhysicsContactEvent {
    pub(crate) fn contact_for(&self, owner: usize) -> Option<ContactDetails> {
        let mut contact = self.contact?;
        if owner != self.owner_a {
            contact.normal = contact.normal.map(|value| -value);
        }
        Some(contact)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PhysicsHit {
    pub(crate) owner_index: usize,
    pub(crate) distance: f64,
    pub(crate) point: [f64; 3],
    pub(crate) normal: [f64; 3],
    pub(crate) is_sensor: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum CastShapeSpec {
    Sphere {
        radius: f64,
    },
    Box {
        half_extents: [f64; 3],
        rotation: [f64; 3],
    },
    Capsule {
        radius: f64,
        half_height: f64,
        rotation: [f64; 3],
    },
}

struct EventCollector(Mutex<Vec<(CollisionEvent, Option<ContactDetails>)>>);

fn contact_details(colliders: &ColliderSet, pair: &ContactPair) -> Option<ContactDetails> {
    let (manifold, contact) = pair.find_deepest_contact()?;
    let a = colliders.get(pair.collider1)?;
    let b = colliders.get(pair.collider2)?;
    let point_a = manifold.subshape_pos1().prepend_to(a.position()) * contact.local_p1;
    let point_b = manifold.subshape_pos2().prepend_to(b.position()) * contact.local_p2;
    Some(ContactDetails {
        point: ((point_a + point_b) * 0.5).to_array(),
        normal: (-manifold.data.normal).to_array(),
        impulse: pair.total_impulse_magnitude(),
    })
}

impl EventHandler for EventCollector {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        colliders: &ColliderSet,
        event: CollisionEvent,
        pair: Option<&ContactPair>,
    ) {
        let contact = if event.started() && !event.sensor() {
            pair.and_then(|pair| {
                let mut details = contact_details(colliders, pair)?;
                if pair.collider1 != event.collider1() {
                    details.normal = details.normal.map(|axis| -axis);
                }
                Some(details)
            })
        } else {
            None
        };
        if let Ok(mut queue) = self.0.lock() {
            queue.push((event, contact));
        }
    }

    fn handle_contact_force_event(
        &self,
        _dt: f64,
        _bodies: &RigidBodySet,
        _colliders: &rapier3d_f64::geometry::ColliderSet,
        _contact_pair: &rapier3d_f64::geometry::ContactPair,
        _total_force_magnitude: f64,
    ) {
    }

    fn handle_soft_body_tear_event(&self, _soft_bodies: &SoftBodySet, _event: &SoftBodyTearEvent) {}
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RigidBodyWrite {
    pub(super) velocity: Option<[f32; 3]>,
    pub(super) angular_velocity: Option<[f32; 3]>,
    pub(super) force_accum: [f64; 3],
    pub(super) has_force: bool,
    pub(super) impulse_accum: [f64; 3],
    pub(super) has_impulse: bool,
}

#[derive(Clone, Debug)]
pub(super) struct CharacterMoveWrite {
    pub(super) component_id: String,
    pub(super) world_translation: [f64; 3],
    pub(super) world_rotation: [f64; 4],
    pub(super) grounded: bool,
    pub(super) is_sliding: bool,
    pub(super) collisions: Vec<CharacterCollision>,
}

#[derive(Clone, Debug)]
pub(crate) struct CharacterMoveResult {
    pub(crate) delta: [f32; 3],
    pub(crate) next_world_translation: [f64; 3],
    pub(crate) grounded: bool,
    pub(crate) is_sliding: bool,
    pub(crate) hit_owners: Vec<usize>,
    pub(crate) collisions: Vec<CharacterCollision>,
}

#[derive(Clone, Debug)]
struct MeshColliderSlot {
    owner: usize,
    handle: ColliderHandle,
    parent_body: Option<usize>,
    offset: [f32; 3],
    convex: bool,
    basis: DMat4,
    /// The Path Mesh it is made from, and the mesh made last.
    path: Option<(PlannedPathMesh, Arc<Mesh>)>,
}

/// A Mesh collider's shape before it joins the world.
struct CookedMesh {
    pose: Pose,
    basis: DMat4,
    convex: bool,
    shape: SharedShape,
    path: Option<(PlannedPathMesh, Arc<Mesh>)>,
}

#[derive(Clone, Debug)]
struct PhysicsBodySlot {
    owner_index: usize,
    component_id: String,
    body_type: RigidBodyType,
    handle: RigidBodyHandle,
    /// A Dynamic body another game controls: kinematic here, following the
    /// poses it receives. See `physics_net.rs`.
    driven: bool,
    /// An Animator's bone that physics has for now. See `physics_loose.rs`.
    loose: bool,
    mass: f64,
    /// How much the wind pushes it. See `physics_wind.rs`.
    wind: f32,
}

#[derive(Clone, Debug)]
struct CharacterControllerSlot {
    owner_index: usize,
    component_id: String,
    body_handle: RigidBodyHandle,
    collider_handle: ColliderHandle,
    radius: f64,
    half_height: f64,
    offset: [f64; 3],
    controller: KinematicCharacterController,
    grounded: bool,
    is_sliding: bool,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct CharacterControllerInfo {
    pub(crate) owner_index: usize,
    pub(crate) component_id: String,
    pub(crate) grounded: bool,
    pub(crate) is_sliding: bool,
    pub(crate) radius: f32,
    pub(crate) height: f32,
    pub(crate) slope_limit_degrees: f32,
    pub(crate) step_height: f32,
    pub(crate) offset: [f64; 3],
}

#[derive(Default)]
pub(crate) struct PhysicsQueryFilter {
    pub(crate) include_sensors: bool,
    pub(crate) exclude_owner: Option<usize>,
    pub(crate) layers: Option<u32>,
}

impl PhysicsQueryFilter {
    fn allows(&self, collider: &rapier3d_f64::geometry::Collider) -> bool {
        self.exclude_owner
            .is_none_or(|owner| collider.user_data != owner as u128)
            && self
                .layers
                .is_none_or(|mask| collider.collision_groups().memberships.bits() & mask != 0)
    }

    fn rapier_filter<'a>(
        &self,
        predicate: &'a impl Fn(ColliderHandle, &rapier3d_f64::geometry::Collider) -> bool,
    ) -> QueryFilter<'a> {
        let mut filter = QueryFilter::default();
        if !self.include_sensors {
            filter = filter.exclude_sensors();
        }
        if self.exclude_owner.is_some() || self.layers.is_some() {
            filter = filter.predicate(predicate);
        }
        filter
    }
}

/// A joint whose motor a script may retarget.
#[derive(Clone, Copy, Debug)]
struct MotorizedJoint {
    handle: rapier3d_f64::dynamics::ImpulseJointHandle,
    axis: rapier3d_f64::dynamics::JointAxis,
    /// The target in force now: the authored one, or a script's.
    velocity: f32,
}

/// How hard a motor corrects a velocity error before Max Force limits it.
const MOTOR_GAIN: f64 = 1.0e4;

/// The axis a joint kind's motor drives, when it can have one.
fn motor_axis(kind: JointKind) -> Option<rapier3d_f64::dynamics::JointAxis> {
    match kind {
        JointKind::Hinge => Some(rapier3d_f64::dynamics::JointAxis::AngX),
        JointKind::Slider => Some(rapier3d_f64::dynamics::JointAxis::LinX),
        _ => None,
    }
}

/// A primitive collider that no moving body carries: on its own, or part of
/// a Static body.
#[derive(Clone)]
struct StaticColliderSlot {
    owner_index: usize,
    collider_index: usize,
    handle: ColliderHandle,
    /// The object with the Static body it is part of.
    parent_body: Option<usize>,
    /// Its size as built, to notice a scale that changed.
    shape: Box<ResolvedShape>,
}

/// The shape of a primitive collider. A mesh is cooked apart.
fn primitive_shape(shape: &ResolvedShape) -> Option<SharedShape> {
    match *shape {
        ResolvedShape::Box {
            half_extents: [x, y, z],
        } => Some(SharedShape::cuboid(x, y, z)),
        ResolvedShape::Sphere { radius } => Some(SharedShape::ball(radius)),
        ResolvedShape::Capsule {
            radius,
            half_height,
        } => Some(SharedShape::capsule_y(half_height, radius)),
        ResolvedShape::Polygon { .. } => polygon_shape(shape),
        ResolvedShape::Mesh { .. } => None,
    }
}

pub(crate) struct PhysicsState {
    world: PhysicsWorld,
    initial_queries: Option<DefaultBroadPhase>,
    body_slots: Vec<PhysicsBodySlot>,
    owner_to_body: Vec<Option<usize>>,
    component_to_body: HashMap<String, usize>,
    static_colliders: Vec<StaticColliderSlot>,
    mesh_colliders: Vec<MeshColliderSlot>,
    /// The shapes imported meshes and Path Meshes were cooked to.
    pub(crate) cooked: Arc<CookedShapes>,
    collider_to_owner: HashMap<ColliderHandle, usize>,
    component_to_collider: HashMap<String, ColliderHandle>,
    cc_slots: Vec<CharacterControllerSlot>,
    component_to_cc: HashMap<String, usize>,
    /// Joints with a motor, by Joint component ID.
    motorized_joints: HashMap<String, MotorizedJoint>,
    bodies_with_forces: Vec<RigidBodyHandle>,
    pending_events: Vec<PhysicsContactEvent>,
    collect_events: bool,
    has_simulation: bool,
    /// Bodies with `driven` set.
    driven_count: usize,
    /// Whether a Dynamic body sits under another Dynamic body, so the
    /// write-back must pose children from their parents' new poses.
    chained_dynamic: bool,
    /// Objects with a Water, whatever its Buoyancy, so raising Buoyancy
    /// during Play lifts bodies on the next tick. See `physics_water.rs`.
    waters: Vec<usize>,
    /// Objects with a Force Volume and the values scripts set. See
    /// `physics_force_volume.rs`.
    force_volumes: force_volume::ForceVolumes,
    /// One per enabled Vehicle on a Dynamic body. See `physics_vehicle.rs`.
    vehicles: Vec<vehicle::VehicleSlot>,
    component_to_vehicle: HashMap<String, usize>,
    /// One-way colliders and the bodies dropping through them. See
    /// `physics_one_way.rs`.
    one_way: one_way::OneWayPlatforms,
    /// See `physics_carry.rs`.
    carried_contacts: carry::CarriedContacts,
    /// See `physics_joint_break.rs`.
    joint_breaks: joint_break::JointBreaks,
    /// See `physics_breakable.rs`.
    breakables: breakable::Breakables,
    /// See `physics_loose.rs`.
    loose: loose::Loose,
    /// See [`PhysicsState::nav_version`].
    nav_version: u64,
    /// Objects whose colliders are never ground: those with a Nav Agent or
    /// a Navigation Obstacle, and all below them.
    nav_skip: Arc<[bool]>,
}

/// A number no other state of the level had in this process.
fn next_nav_version() -> u64 {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

impl Clone for PhysicsState {
    fn clone(&self) -> Self {
        let mut world = PhysicsWorld {
            gravity: self.world.gravity,
            integration_parameters: self.world.integration_parameters,
            physics_pipeline: PhysicsPipeline::new(),
            collision_pipeline: CollisionPipeline::new(),
            islands: self.world.islands.clone(),
            broad_phase: self.world.broad_phase.clone(),
            narrow_phase: self.world.narrow_phase.clone(),
            bodies: self.world.bodies.clone(),
            colliders: self.world.colliders.clone(),
            impulse_joints: self.world.impulse_joints.clone(),
            multibody_joints: self.world.multibody_joints.clone(),
            soft_bodies: self.world.soft_bodies.clone(),
            ccd_solver: CCDSolver::new(),
        };
        let _ = (
            &mut world.bodies as &mut RigidBodySet,
            &mut world.islands as &mut IslandManager,
            &mut world.broad_phase as &mut DefaultBroadPhase,
            &mut world.narrow_phase as &mut NarrowPhase,
            &mut world.impulse_joints as &mut ImpulseJointSet,
            &mut world.multibody_joints as &mut MultibodyJointSet,
            &mut world.soft_bodies as &mut SoftBodySet,
        );
        Self {
            world,
            initial_queries: self.initial_queries.clone(),
            body_slots: self.body_slots.clone(),
            owner_to_body: self.owner_to_body.clone(),
            component_to_body: self.component_to_body.clone(),
            static_colliders: self.static_colliders.clone(),
            mesh_colliders: self.mesh_colliders.clone(),
            cooked: Arc::clone(&self.cooked),
            collider_to_owner: self.collider_to_owner.clone(),
            component_to_collider: self.component_to_collider.clone(),
            cc_slots: self.cc_slots.clone(),
            component_to_cc: self.component_to_cc.clone(),
            motorized_joints: self.motorized_joints.clone(),
            bodies_with_forces: self.bodies_with_forces.clone(),
            pending_events: self.pending_events.clone(),
            collect_events: self.collect_events,
            has_simulation: self.has_simulation,
            driven_count: self.driven_count,
            chained_dynamic: self.chained_dynamic,
            waters: self.waters.clone(),
            force_volumes: self.force_volumes.clone(),
            vehicles: self.vehicles.clone(),
            component_to_vehicle: self.component_to_vehicle.clone(),
            one_way: self.one_way.clone(),
            carried_contacts: self.carried_contacts.clone(),
            joint_breaks: self.joint_breaks.clone(),
            breakables: self.breakables.clone(),
            loose: self.loose.clone(),
            nav_version: self.nav_version,
            nav_skip: Arc::clone(&self.nav_skip),
        }
    }
}

impl std::fmt::Debug for PhysicsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PhysicsState")
            .field("body_count", &self.body_slots.len())
            .field("cc_count", &self.cc_slots.len())
            .field("static_collider_count", &self.static_colliders.len())
            .finish()
    }
}

struct BodyAuthoring {
    owner_index: usize,
    component_id: String,
    body_type: RigidBodyType,
    mass: f32,
    linear_damping: f32,
    angular_damping: f32,
    gravity_scale: f32,
    lock_translation: [bool; 3],
    lock_rotation: [bool; 3],
    ccd: bool,
    wind: f32,
}

struct JointAuthoring {
    owner_index: usize,
    component_index: usize,
    component_id: String,
    kind: JointKind,
    connected_body: Option<String>,
    anchor: [f32; 3],
    connected_anchor: [f32; 3],
    axis: [f32; 3],
    limits: Option<[f32; 2]>,
    rest_length: f32,
    stiffness: f32,
    damping: f32,
    collide_connected: bool,
    motor: Option<rot_scene::component_scene::JointMotor>,
    break_force: Option<f32>,
    break_torque: Option<f32>,
}

struct CharacterAuthoring {
    owner_index: usize,
    component_id: String,
    radius: f32,
    height: f32,
    offset: [f32; 3],
    slope_limit_degrees: f32,
    step_height: f32,
    skin_width: f32,
    snap_to_ground: f32,
}

fn pose_from_world(matrix: DMat4, rotation: DQuat) -> Result<Pose, String> {
    let pos = matrix.w_axis.truncate();
    let rot = rotation.normalize();
    if !pos.is_finite() || !rot.is_finite() {
        return Err("rigid body world transform must be finite".into());
    }
    Ok(Pose::from_parts(
        Vector::new(pos.x, pos.y, pos.z),
        Rotation::from_array([rot.x, rot.y, rot.z, rot.w]),
    ))
}

/// A mesh in the space its collider is cooked in.
pub(crate) fn mesh_basis(world: DMat4, rotation: DQuat) -> DMat4 {
    mesh_pose_and_transform(world, rotation, [0.0; 3]).1
}

fn mesh_pose_and_transform(world: DMat4, rotation: DQuat, offset: [f32; 3]) -> (Pose, DMat4) {
    let center = world.transform_point3(DVec3::from_array(offset.map(f64::from)));
    let mut basis = world;
    basis.w_axis = glam::DVec4::W;
    let rotation = rotation.normalize();
    (
        Pose::from_parts(
            Vector::from_array(center.to_array()),
            Rotation::from_array(rotation.to_array()),
        ),
        DMat4::from_quat(rotation.conjugate()) * basis,
    )
}

/// A Polygon collider as one convex prism, or a compound of them for a
/// concave outline.
pub(crate) fn polygon_shape(shape: &ResolvedShape) -> Option<SharedShape> {
    let mut prisms = shape
        .polygon_prisms()
        .into_iter()
        .map(|corners| {
            let points: Vec<_> = corners.into_iter().map(Vector::from_array).collect();
            SharedShape::convex_hull(&points)
        })
        .collect::<Option<Vec<_>>>()?;
    match prisms.len() {
        0 => None,
        1 => prisms.pop(),
        _ => Some(SharedShape::compound(
            prisms
                .into_iter()
                .map(|prism| (Pose::IDENTITY, prism))
                .collect(),
        )),
    }
}

fn locked_axes(lock_translation: [bool; 3], lock_rotation: [bool; 3]) -> LockedAxes {
    let mut axes = LockedAxes::empty();
    if lock_translation[0] {
        axes |= LockedAxes::TRANSLATION_LOCKED_X;
    }
    if lock_translation[1] {
        axes |= LockedAxes::TRANSLATION_LOCKED_Y;
    }
    if lock_translation[2] {
        axes |= LockedAxes::TRANSLATION_LOCKED_Z;
    }
    if lock_rotation[0] {
        axes |= LockedAxes::ROTATION_LOCKED_X;
    }
    if lock_rotation[1] {
        axes |= LockedAxes::ROTATION_LOCKED_Y;
    }
    if lock_rotation[2] {
        axes |= LockedAxes::ROTATION_LOCKED_Z;
    }
    axes
}

pub(crate) type LayerOverrides = BTreeMap<String, LayerAssignment>;

#[derive(Clone, Copy)]
pub(crate) struct CollisionLayers<'a> {
    pub(crate) settings: &'a PhysicsSettings,
    pub(crate) overrides: Option<&'a LayerOverrides>,
}

impl CollisionLayers<'_> {
    pub(crate) fn assignment(&self, object: &ObjectNode) -> LayerAssignment {
        self.overrides
            .and_then(|layers| layers.get(&object.id))
            .copied()
            .unwrap_or_else(|| object.layer_assignment())
    }

    pub(crate) fn effective_layer(&self, object: &ObjectNode) -> u8 {
        self.settings.effective_layer(self.assignment(object))
    }
}

/// Rapier's rule for a Physics Material combine rule. Rapier, like Unity
/// and Unreal, uses the higher of two different rules in this same order.
pub(crate) fn combine_rule(rule: CombineRule) -> CoefficientCombineRule {
    match rule {
        CombineRule::Average => CoefficientCombineRule::Average,
        CombineRule::Minimum => CoefficientCombineRule::Min,
        CombineRule::Multiply => CoefficientCombineRule::Multiply,
        CombineRule::Maximum => CoefficientCombineRule::Max,
    }
}

/// What a collider's contacts use: its Physics Material when it names one,
/// else its own values. A named file Play does not hold stops Play with an
/// error naming the collider and the file.
pub(crate) fn slot_surface(
    scene: &ComponentScene,
    slot: &ComponentColliderSlot,
) -> Result<ColliderSurface, Diagnostic> {
    collider_surface(
        slot.friction,
        slot.bounciness,
        slot.material.as_deref(),
        &scene.physics_materials,
    )
    .map_err(|message| {
        Diagnostic::plain(
            DiagnosticCode::InvalidAuthoring,
            Phase::Setup,
            &format!(
                "Collider {} on {}: {message}",
                slot.component_id, slot.owner_id
            ),
        )
    })
}

fn layer_groups(object: &ObjectNode, layers: CollisionLayers<'_>) -> InteractionGroups {
    let layer = layers.effective_layer(object);
    InteractionGroups::new(
        Group::from_bits_retain(1 << layer),
        Group::from_bits_retain(layers.settings.mask(layer)),
        InteractionTestMode::And,
    )
}

impl PhysicsState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        colliders: &[ComponentColliderSlot],
        meshes: &CollisionMeshes,
        fixed_dt: f64,
        collect_events: bool,
        layers: CollisionLayers<'_>,
    ) -> Result<Option<Self>, Diagnostic> {
        Self::build_or_empty(
            scene,
            hierarchy,
            local,
            world_matrices,
            world_rotations,
            colliders,
            meshes,
            fixed_dt,
            collect_events,
            layers,
            false,
            &[],
        )
    }

    /// `build`, which gives a scene without physics no world unless
    /// `keep_empty` asks for one to remember broken joints in, and takes the
    /// shapes in `known` in place of cooking them again.
    #[allow(clippy::too_many_arguments)]
    fn build_or_empty(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        colliders: &[ComponentColliderSlot],
        meshes: &CollisionMeshes,
        fixed_dt: f64,
        collect_events: bool,
        layers: CollisionLayers<'_>,
        keep_empty: bool,
        known: &[&CookedShapes],
    ) -> Result<Option<Self>, Diagnostic> {
        let mut authored_bodies = Vec::new();
        let mut authored_joints = Vec::new();
        let mut authored_ccs = Vec::new();
        let mut waters = Vec::new();
        let mut authored_vehicles = Vec::new();
        let mut owner_to_body = vec![None; scene.objects.len()];
        let mut owner_id_to_index = HashMap::with_capacity(scene.objects.len());
        for (idx, obj) in scene.objects.iter().enumerate() {
            owner_id_to_index.insert(obj.id.as_str(), idx);
        }

        for &owner_index in &hierarchy.order {
            if !hierarchy.effectively_enabled[owner_index] {
                continue;
            }
            for (component_index, component) in
                scene.objects[owner_index].components.iter().enumerate()
            {
                if !component.enabled {
                    continue;
                }
                match &component.kind {
                    Component::RigidBody {
                        body_type,
                        mass,
                        linear_damping,
                        angular_damping,
                        gravity_scale,
                        lock_translation,
                        lock_rotation,
                        ccd,
                        wind,
                    } => {
                        let slot_idx = authored_bodies.len();
                        owner_to_body[owner_index] = Some(slot_idx);
                        authored_bodies.push(BodyAuthoring {
                            owner_index,
                            component_id: component.id.clone(),
                            body_type: *body_type,
                            mass: *mass,
                            linear_damping: *linear_damping,
                            angular_damping: *angular_damping,
                            gravity_scale: *gravity_scale,
                            lock_translation: *lock_translation,
                            lock_rotation: *lock_rotation,
                            ccd: *ccd,
                            wind: *wind,
                        });
                    }
                    Component::Joint {
                        kind,
                        connected_body,
                        anchor,
                        connected_anchor,
                        axis,
                        limits,
                        rest_length,
                        stiffness,
                        damping,
                        collide_connected,
                        motor,
                        break_force,
                        break_torque,
                    } => {
                        authored_joints.push(JointAuthoring {
                            owner_index,
                            component_index,
                            component_id: component.id.clone(),
                            kind: *kind,
                            connected_body: connected_body.clone(),
                            anchor: *anchor,
                            connected_anchor: *connected_anchor,
                            axis: *axis,
                            limits: *limits,
                            rest_length: *rest_length,
                            stiffness: *stiffness,
                            damping: *damping,
                            collide_connected: *collide_connected,
                            motor: *motor,
                            break_force: *break_force,
                            break_torque: *break_torque,
                        });
                    }
                    Component::CharacterController {
                        radius,
                        height,
                        offset,
                        slope_limit_degrees,
                        step_height,
                        skin_width,
                        snap_to_ground,
                    } => {
                        authored_ccs.push(CharacterAuthoring {
                            owner_index,
                            component_id: component.id.clone(),
                            radius: *radius,
                            height: *height,
                            offset: *offset,
                            slope_limit_degrees: *slope_limit_degrees,
                            step_height: *step_height,
                            skin_width: *skin_width,
                            snap_to_ground: *snap_to_ground,
                        });
                    }
                    Component::Water(_) => waters.push(owner_index),
                    Component::Vehicle(vehicle) => {
                        authored_vehicles.push(vehicle::VehicleAuthoring {
                            owner_index,
                            component_id: component.id.clone(),
                            vehicle: vehicle.clone(),
                        });
                    }
                    _ => {}
                }
            }
        }

        if !keep_empty
            && authored_bodies.is_empty()
            && authored_ccs.is_empty()
            && authored_joints.is_empty()
            && colliders.is_empty()
        {
            return Ok(None);
        }

        // Propagate owning body from parents so child colliders without their own
        // RigidBody form a compound body with their nearest RigidBody ancestor.
        let mut attached_owner_to_body = owner_to_body.clone();
        for &owner_index in &hierarchy.order {
            if attached_owner_to_body[owner_index].is_none() {
                if let Some(parent) = hierarchy.parents[owner_index] {
                    attached_owner_to_body[owner_index] = attached_owner_to_body[parent];
                }
            }
        }

        let mut cooked = CookedShapes::default();
        let mut cooked_meshes = HashMap::<usize, CookedMesh>::new();
        let mut non_sensor_counts = vec![0usize; authored_bodies.len()];
        for (index, slot) in colliders.iter().enumerate() {
            if let rot_scene::ColliderShape::Mesh { convex } = slot.collider.shape {
                let owner = slot.owner_index;
                // A Path Mesh is solid as it is drawn, in place of a Geometry.
                let path = PlannedPathMesh::of_object(
                    scene,
                    &hierarchy.parents,
                    &hierarchy.effectively_enabled,
                    meshes,
                    owner,
                )
                .map(|planned| {
                    let made = Arc::clone(&planned.made(world_matrices).mesh);
                    (planned, made)
                });
                let geometry = scene.objects[owner].collider_geometry();
                let convex = convex
                    || attached_owner_to_body[owner].is_some_and(|body| {
                        authored_bodies[body].body_type == RigidBodyType::Dynamic
                    });
                let (pose, basis) = mesh_pose_and_transform(
                    world_matrices[owner],
                    world_rotations[owner],
                    slot.collider.offset,
                );
                let imported = match (&path, geometry) {
                    (Some((_, made)), _) => Some(made),
                    (None, Some(Geometry::Imported { asset })) => meshes.get(asset),
                    _ => None,
                };
                let shape = match imported {
                    Some(mesh) => cooked.cook(mesh, basis, convex, known.iter().copied()),
                    None => geometry
                        .and_then(|geometry| collider_mesh(geometry, meshes))
                        .and_then(|mesh| cook_mesh(mesh, basis, convex)),
                };
                let Some(shape) = shape else {
                    continue;
                };
                cooked_meshes.insert(
                    index,
                    CookedMesh {
                        pose,
                        basis,
                        convex,
                        shape,
                        path,
                    },
                );
            }
            if slot.collider.enabled && slot.collider.role == ColliderRole::Blocker {
                if let Some(body_idx) = attached_owner_to_body[slot.owner_index] {
                    non_sensor_counts[body_idx] += 1;
                }
            }
        }

        let mut physics_world = PhysicsWorld::new();
        let gravity = scene.gravity.unwrap_or([0.0, -9.81, 0.0]);
        physics_world.gravity = Vector::new(
            f64::from(gravity[0]),
            f64::from(gravity[1]),
            f64::from(gravity[2]),
        );
        physics_world.integration_parameters.dt = fixed_dt;

        let active_events = if collect_events {
            ActiveEvents::COLLISION_EVENTS
        } else {
            ActiveEvents::empty()
        };

        let mut body_slots = Vec::with_capacity(authored_bodies.len());
        let mut body_poses = Vec::with_capacity(authored_bodies.len());
        let mut component_to_body = HashMap::with_capacity(authored_bodies.len());

        for (slot_idx, authored) in authored_bodies.iter().enumerate() {
            let pose = pose_from_world(
                world_matrices[authored.owner_index],
                world_rotations[authored.owner_index],
            )
            .map_err(|msg| {
                Diagnostic::plain(
                    DiagnosticCode::InvalidOutput,
                    Phase::Setup,
                    &format!("{}: {msg}", scene.objects[authored.owner_index].id),
                )
            })?;
            let mut builder = match authored.body_type {
                RigidBodyType::Dynamic => RigidBodyBuilder::dynamic(),
                RigidBodyType::Kinematic => RigidBodyBuilder::kinematic_position_based(),
                RigidBodyType::Static => RigidBodyBuilder::fixed(),
            }
            .pose(pose)
            .user_data((authored.owner_index + 1) as u128)
            .linear_damping(f64::from(authored.linear_damping))
            .angular_damping(f64::from(authored.angular_damping))
            .gravity_scale(f64::from(authored.gravity_scale))
            .ccd_enabled(authored.ccd)
            .locked_axes(locked_axes(
                authored.lock_translation,
                authored.lock_rotation,
            ));

            if authored.body_type == RigidBodyType::Dynamic && non_sensor_counts[slot_idx] == 0 {
                builder = builder.additional_mass(f64::from(authored.mass));
            }

            let handle = physics_world.bodies.insert(builder.build());
            component_to_body.insert(authored.component_id.clone(), slot_idx);
            body_poses.push(pose);
            body_slots.push(PhysicsBodySlot {
                owner_index: authored.owner_index,
                component_id: authored.component_id.clone(),
                body_type: authored.body_type,
                handle,
                driven: false,
                loose: false,
                mass: f64::from(authored.mass),
                wind: authored.wind,
            });
        }

        let mut collider_to_owner = HashMap::with_capacity(colliders.len() + authored_ccs.len());
        let mut component_to_collider = HashMap::with_capacity(colliders.len());
        let mut static_colliders = Vec::new();
        let mut mesh_colliders = Vec::new();
        let mut one_way = one_way::OneWayPlatforms::default();
        for (index, slot) in colliders.iter().enumerate() {
            let (collider_pose, builder, mesh, primitive) =
                if matches!(slot.collider.shape, rot_scene::ColliderShape::Mesh { .. }) {
                    let Some(cooked) = cooked_meshes.remove(&index) else {
                        continue;
                    };
                    (
                        cooked.pose,
                        ColliderBuilder::new(cooked.shape),
                        Some((cooked.basis, cooked.convex, cooked.path)),
                        None,
                    )
                } else {
                    let collider_transform = world_collider_transform(
                        &local[slot.owner_index],
                        world_matrices[slot.owner_index],
                        world_rotations[slot.owner_index],
                        hierarchy.parents[slot.owner_index].is_some(),
                    )
                    .map_err(|msg| {
                        Diagnostic::plain(DiagnosticCode::InvalidOutput, Phase::Setup, &msg)
                    })?;
                    let Some(resolved) =
                        slot.collider.resolve(&collider_transform).map_err(|err| {
                            Diagnostic::plain(
                                DiagnosticCode::InvalidOutput,
                                Phase::Setup,
                                &err.to_string(),
                            )
                        })?
                    else {
                        continue;
                    };
                    let pose = Pose::from_parts(
                        Vector::from_array(resolved.center),
                        Rotation::from_array(resolved.rotation),
                    );
                    let Some(shape) = primitive_shape(&resolved.shape) else {
                        return Err(Diagnostic::plain(
                            DiagnosticCode::InvalidOutput,
                            Phase::Setup,
                            &format!(
                                "{}: the polygon collider could not be built",
                                slot.component_id
                            ),
                        ));
                    };
                    (
                        pose,
                        ColliderBuilder::new(shape),
                        None,
                        Some(resolved.shape),
                    )
                };
            let surface = slot_surface(scene, slot)?;
            let mut cb = builder
                .sensor(slot.collider.role == ColliderRole::Sensor)
                .friction(f64::from(surface.friction))
                .friction_combine_rule(combine_rule(surface.friction_combine))
                .restitution(f64::from(surface.bounciness))
                .restitution_combine_rule(combine_rule(surface.bounce_combine))
                .active_events(active_events)
                .collision_groups(layer_groups(&scene.objects[slot.owner_index], layers))
                .user_data(slot.owner_index as u128);
            if collect_events {
                cb = cb.active_collision_types(
                    ActiveCollisionTypes::default()
                        | ActiveCollisionTypes::KINEMATIC_FIXED
                        | ActiveCollisionTypes::KINEMATIC_KINEMATIC,
                );
            }
            // Only one-way colliders turn the contact hook on.
            if slot.one_way.is_some() {
                cb = cb.active_hooks(ActiveHooks::MODIFY_SOLVER_CONTACTS);
            }

            let handle = if let Some(body_idx) = attached_owner_to_body[slot.owner_index] {
                let authored = &authored_bodies[body_idx];
                if authored.body_type == RigidBodyType::Dynamic {
                    let attached_mass = if slot.collider.role == ColliderRole::Sensor {
                        0.0
                    } else {
                        let count = non_sensor_counts[body_idx].max(1) as f64;
                        f64::from(authored.mass) / count
                    };
                    cb = cb.mass(attached_mass);
                }
                let relative_pose = body_poses[body_idx].inverse() * collider_pose;
                cb = cb.position(relative_pose);
                physics_world.colliders.insert_with_parent(
                    cb.build(),
                    body_slots[body_idx].handle,
                    &mut physics_world.bodies,
                )
            } else {
                cb = cb.position(collider_pose);
                physics_world.colliders.insert(cb.build())
            };
            let body = attached_owner_to_body[slot.owner_index].map(|index| &body_slots[index]);
            if let Some(shape) = primitive
                .filter(|_| body.is_none_or(|body| body.body_type == RigidBodyType::Static))
            {
                static_colliders.push(StaticColliderSlot {
                    owner_index: slot.owner_index,
                    collider_index: index,
                    handle,
                    parent_body: body.map(|body| body.owner_index),
                    shape: Box::new(shape),
                });
            }
            if let Some((basis, convex, path)) = mesh {
                mesh_colliders.push(MeshColliderSlot {
                    owner: slot.owner_index,
                    handle,
                    parent_body: attached_owner_to_body[slot.owner_index]
                        .map(|index| body_slots[index].owner_index),
                    offset: slot.collider.offset,
                    convex,
                    basis,
                    path,
                });
            }
            if let Some(side) = slot.one_way {
                one_way.add(handle, side);
            }
            collider_to_owner.insert(handle, slot.owner_index);
            component_to_collider.insert(slot.component_id.clone(), handle);
        }

        // Build Impulse Joints attached to authored RigidBodies.
        let mut world_anchor_handle = None;
        let mut motorized_joints = HashMap::new();
        let mut joint_breaks = joint_break::JointBreaks::default();
        for j in &authored_joints {
            let Some(body1_idx) = owner_to_body[j.owner_index] else {
                continue;
            };
            let body1 = body_slots[body1_idx].handle;
            let (body2, connected) = match j.connected_body.as_deref() {
                Some(target_id) => {
                    let Some(&target_idx) = owner_id_to_index.get(target_id) else {
                        continue;
                    };
                    let Some(body2_idx) = owner_to_body[target_idx] else {
                        continue;
                    };
                    (body_slots[body2_idx].handle, Some(target_idx))
                }
                None => (
                    *world_anchor_handle.get_or_insert_with(|| {
                        physics_world
                            .bodies
                            .insert(RigidBodyBuilder::fixed().pose(Pose::IDENTITY).build())
                    }),
                    None,
                ),
            };
            let mut joint = build_generic_joint(j);
            if j.kind == JointKind::Ball && j.limits.is_some() {
                ragdoll::measure_from_authored_pose(
                    &mut joint,
                    scene,
                    &hierarchy.parents,
                    j.owner_index,
                    connected,
                );
            }
            joint.user_data = ((j.owner_index as u128) << 64) | j.component_index as u128;
            let handle = physics_world
                .impulse_joints
                .insert(body1, body2, joint, true);
            joint_breaks.add(
                j,
                connected,
                [
                    Some(body1_idx),
                    connected.and_then(|row| owner_to_body[row]),
                ],
                handle,
            );
            if let (Some(motor), Some(axis)) = (j.motor, motor_axis(j.kind)) {
                motorized_joints.insert(
                    j.component_id.clone(),
                    MotorizedJoint {
                        handle,
                        axis,
                        velocity: motor.target_velocity,
                    },
                );
            }
        }

        // Build Kinematic Character Controllers.
        let mut cc_slots = Vec::with_capacity(authored_ccs.len());
        let mut component_to_cc = HashMap::with_capacity(authored_ccs.len());
        for (slot_idx, cc) in authored_ccs.iter().enumerate() {
            let pose = pose_from_world(
                world_matrices[cc.owner_index],
                world_rotations[cc.owner_index],
            )
            .map_err(|msg| {
                Diagnostic::plain(
                    DiagnosticCode::InvalidOutput,
                    Phase::Setup,
                    &format!("{}: {msg}", scene.objects[cc.owner_index].id),
                )
            })?;
            let radius = f64::from(cc.radius);
            let half_height = ((f64::from(cc.height) - 2.0 * radius) * 0.5).max(0.0);
            let offset = [
                f64::from(cc.offset[0]),
                f64::from(cc.offset[1]),
                f64::from(cc.offset[2]),
            ];
            let body_handle = physics_world.bodies.insert(
                RigidBodyBuilder::kinematic_position_based()
                    .pose(pose)
                    .build(),
            );
            let collider = ColliderBuilder::capsule_y(half_height, radius)
                .position(Pose::from_translation(Vector::from_array(offset)))
                .active_events(active_events)
                .collision_groups(layer_groups(&scene.objects[cc.owner_index], layers))
                .active_collision_types(if collect_events {
                    ActiveCollisionTypes::default()
                        | ActiveCollisionTypes::KINEMATIC_FIXED
                        | ActiveCollisionTypes::KINEMATIC_KINEMATIC
                } else {
                    ActiveCollisionTypes::default()
                })
                .user_data(cc.owner_index as u128)
                .build();
            let collider_handle = physics_world.colliders.insert_with_parent(
                collider,
                body_handle,
                &mut physics_world.bodies,
            );
            collider_to_owner.insert(collider_handle, cc.owner_index);

            let autostep = (cc.step_height > 0.0).then_some(CharacterAutostep {
                max_height: CharacterLength::Absolute(f64::from(cc.step_height)),
                min_width: CharacterLength::Absolute((radius * 0.5).max(0.05)),
                include_dynamic_bodies: true,
            });
            let slope_rad = f64::from(cc.slope_limit_degrees).to_radians();
            let controller = KinematicCharacterController {
                up: Vector::Y,
                offset: CharacterLength::Absolute(f64::from(cc.skin_width)),
                slide: true,
                autostep,
                max_slope_climb_angle: slope_rad,
                min_slope_slide_angle: slope_rad,
                snap_to_ground: (cc.snap_to_ground > 0.0)
                    .then_some(CharacterLength::Absolute(f64::from(cc.snap_to_ground))),
                normal_nudge_factor: 1.0e-4,
            };
            component_to_cc.insert(cc.component_id.clone(), slot_idx);
            cc_slots.push(CharacterControllerSlot {
                owner_index: cc.owner_index,
                component_id: cc.component_id.clone(),
                body_handle,
                collider_handle,
                radius,
                half_height,
                offset,
                controller,
                grounded: false,
                is_sliding: false,
            });
        }

        let is_dynamic = |owner: usize| {
            owner_to_body[owner]
                .is_some_and(|slot| body_slots[slot].body_type == RigidBodyType::Dynamic)
        };
        let chained_dynamic = body_slots.iter().any(|slot| {
            is_dynamic(slot.owner_index)
                && std::iter::successors(hierarchy.parents[slot.owner_index], |&row| {
                    hierarchy.parents[row]
                })
                .any(is_dynamic)
        });
        let has_simulation = body_slots
            .iter()
            .any(|b| b.body_type != RigidBodyType::Static)
            || !authored_joints.is_empty()
            || !cc_slots.is_empty();

        let initial_queries = if has_simulation {
            Some(initial_query_phase(&mut physics_world))
        } else {
            physics_world.detect_collisions(&(), &());
            None
        };
        let mut state = Self {
            world: physics_world,
            initial_queries,
            body_slots,
            owner_to_body,
            component_to_body,
            static_colliders,
            mesh_colliders,
            cooked: Arc::new(cooked),
            collider_to_owner,
            component_to_collider,
            cc_slots,
            component_to_cc,
            motorized_joints,
            bodies_with_forces: Vec::new(),
            pending_events: Vec::new(),
            carried_contacts: Default::default(),
            joint_breaks,
            breakables: Default::default(),
            loose: Default::default(),
            collect_events,
            has_simulation,
            driven_count: 0,
            chained_dynamic,
            waters,
            force_volumes: force_volume::ForceVolumes::of(scene),
            vehicles: Vec::new(),
            component_to_vehicle: HashMap::new(),
            one_way,
            nav_version: next_nav_version(),
            nav_skip: super::navigation::skipped(
                scene
                    .objects
                    .iter()
                    .enumerate()
                    .filter(|(_, object)| {
                        object.components.iter().any(|part| {
                            matches!(
                                part.kind,
                                Component::NavAgent(_) | Component::NavObstacle(_)
                            )
                        })
                    })
                    .map(|(owner, _)| owner),
                &hierarchy.parents,
            )
            .into(),
        };
        if !authored_vehicles.is_empty() {
            state.build_vehicles(authored_vehicles, scene, world_matrices, layers);
        }
        state.find_loaded_joints();
        state.find_breakables(scene, hierarchy);
        Ok(Some(state))
    }

    pub(crate) fn sync_collision_layers(
        &mut self,
        scene: &ComponentScene,
        layers: CollisionLayers<'_>,
    ) {
        for (&handle, &owner) in &self.collider_to_owner {
            let groups = layer_groups(&scene.objects[owner], layers);
            if self.world.colliders[handle].collision_groups() != groups {
                self.world.colliders[handle].set_collision_groups(groups);
            }
        }
        self.sync_vehicle_layers(scene, layers);
        self.retain_allowed_events(scene, layers);
    }

    fn retain_allowed_events(&mut self, scene: &ComponentScene, layers: CollisionLayers<'_>) {
        self.pending_events.retain(|event| {
            let layer = |owner: usize| {
                scene
                    .objects
                    .get(owner)
                    .map(|object| layers.effective_layer(object))
            };
            layer(event.owner_a)
                .zip(layer(event.owner_b))
                .is_some_and(|(a, b)| layers.settings.collides(a, b))
        });
    }

    pub(crate) fn has_colliders(&self) -> bool {
        !self.world.colliders.is_empty()
    }

    /// How many bodies and colliders the world holds.
    #[cfg(test)]
    pub(crate) fn held(&self) -> [usize; 2] {
        [self.body_slots.len(), self.component_to_collider.len()]
    }

    pub(crate) fn has_simulation(&self) -> bool {
        self.has_simulation
    }

    pub(crate) fn pending_events(&self) -> &[PhysicsContactEvent] {
        &self.pending_events
    }

    pub(crate) fn clear_pending_events(&mut self) {
        self.pending_events.clear();
        self.joint_breaks.pending.clear();
    }

    pub(crate) fn character_info(&self, component_id: &str) -> Option<CharacterControllerInfo> {
        let &slot_idx = self.component_to_cc.get(component_id)?;
        let slot = &self.cc_slots[slot_idx];
        Some(CharacterControllerInfo {
            owner_index: slot.owner_index,
            component_id: slot.component_id.clone(),
            grounded: slot.grounded,
            is_sliding: slot.is_sliding,
            radius: slot.radius as f32,
            height: (2.0 * (slot.half_height + slot.radius)) as f32,
            slope_limit_degrees: slot.controller.max_slope_climb_angle.to_degrees() as f32,
            step_height: slot
                .controller
                .autostep
                .map_or(0.0, |a| match a.max_height {
                    CharacterLength::Absolute(v) => v as f32,
                    CharacterLength::Relative(v) => v as f32,
                }),
            offset: slot.offset,
        })
    }

    fn queries<'a>(&'a self, filter: QueryFilter<'a>) -> QueryPipeline<'a> {
        let broad_phase = self
            .initial_queries
            .as_ref()
            .unwrap_or(&self.world.broad_phase);
        broad_phase.as_query_pipeline(
            self.world.narrow_phase.query_dispatcher(),
            &self.world.bodies,
            &self.world.colliders,
            filter,
        )
    }

    /// Whether navigation treats a collider as fixed ground or obstacle:
    /// solid, not owned by a skipped object, and not on a moving body.
    fn nav_solid(&self, collider: &rapier3d_f64::geometry::Collider, skip: &[bool]) -> bool {
        !collider.is_sensor()
            && !skip
                .get(collider.user_data as usize)
                .copied()
                .unwrap_or(false)
            && collider.parent().is_none_or(|body| {
                self.world
                    .bodies
                    .get(body)
                    .is_none_or(|body| body.is_fixed())
            })
    }

    /// Changes whenever a collider navigation may bake from was added,
    /// moved, resized or taken away. Compared for being equal only.
    pub(crate) fn nav_version(&self) -> u64 {
        self.nav_version
    }

    /// Every collider navigation bakes from.
    pub(crate) fn nav_solids(&self) -> Vec<NavSolid> {
        self.world
            .colliders
            .iter()
            .filter(|(_, collider)| {
                collider.is_enabled() && self.nav_solid(collider, &self.nav_skip)
            })
            .filter_map(|(_, collider)| {
                // A body moved this tick places its colliders when it steps.
                let body = collider
                    .parent()
                    .and_then(|body| self.world.bodies.get(body))
                    .zip(collider.position_wrt_parent());
                let pose = body.map_or(*collider.position(), |(body, relative)| {
                    *body.position() * *relative
                });
                NavSolid::new(collider.shared_shape().clone(), pose)
            })
            .collect()
    }

    /// World bounds of every collider navigation bakes from.
    #[cfg(test)]
    pub(crate) fn nav_skip(&self) -> &[bool] {
        &self.nav_skip
    }

    #[cfg(test)]
    pub(crate) fn nav_bounds(&self, skip: &[bool]) -> Option<([f64; 3], [f64; 3])> {
        let mut bounds: Option<([f64; 3], [f64; 3])> = None;
        for (_, collider) in self.world.colliders.iter() {
            if !self.nav_solid(collider, skip) {
                continue;
            }
            let aabb = collider.compute_aabb();
            let (low, high) = (
                [aabb.mins.x, aabb.mins.y, aabb.mins.z],
                [aabb.maxs.x, aabb.maxs.y, aabb.maxs.z],
            );
            if !low.iter().chain(&high).all(|value| value.is_finite()) {
                continue;
            }
            bounds = Some(match bounds {
                None => (low, high),
                Some((min, max)) => (
                    std::array::from_fn(|axis| min[axis].min(low[axis])),
                    std::array::from_fn(|axis| max[axis].max(high[axis])),
                ),
            });
        }
        bounds
    }

    /// The first fixed surface straight below a point: its height and the Y
    /// of its normal. A point inside a solid reports that point itself.
    #[cfg(test)]
    pub(crate) fn nav_ground(&self, skip: &[bool], x: f64, top: f64, z: f64) -> Option<(f64, f64)> {
        let ray = Ray::new(Vector::new(x, top, z), Vector::new(0.0, -1.0, 0.0));
        let predicate =
            |_, collider: &rapier3d_f64::geometry::Collider| self.nav_solid(collider, skip);
        let filter = QueryFilter::default()
            .exclude_sensors()
            .predicate(&predicate);
        let (_, hit) = self
            .queries(filter)
            .cast_ray_and_get_normal(&ray, 1.0e6, true)?;
        Some((top - hit.time_of_impact, hit.normal.y))
    }

    /// The X and Z bounds of every collider navigation bakes from, as
    /// `[min x, min z, max x, max z]`.
    #[cfg(test)]
    pub(crate) fn nav_footprints(&self, skip: &[bool]) -> Vec<[f64; 4]> {
        self.world
            .colliders
            .iter()
            .filter(|(_, collider)| self.nav_solid(collider, skip))
            .map(|(_, collider)| {
                let aabb = collider.compute_aabb();
                [aabb.mins.x, aabb.mins.z, aabb.maxs.x, aabb.maxs.z]
            })
            .filter(|bounds| bounds.iter().all(|value| value.is_finite()))
            .collect()
    }

    /// Every fixed solid a vertical line through `(x, z)` below `top`
    /// passes through, as `(top, bottom, normal Y at the top)`, in no
    /// particular order. A collider counts as solid from where the line
    /// enters it from above to where it enters it from below, so a mesh
    /// collider is one solid between its highest and lowest faces there.
    #[cfg(test)]
    pub(crate) fn nav_column(
        &self,
        skip: &[bool],
        x: f64,
        top: f64,
        z: f64,
        solids: &mut Vec<(f64, f64, f64)>,
    ) {
        let down = Ray::new(Vector::new(x, top, z), Vector::new(0.0, -1.0, 0.0));
        let predicate =
            |_, collider: &rapier3d_f64::geometry::Collider| self.nav_solid(collider, skip);
        let filter = QueryFilter::default()
            .exclude_sensors()
            .predicate(&predicate);
        let queries = self.queries(filter);
        for (_, collider, hit) in queries.intersect_ray(down, 1.0e6, true) {
            let surface = top - hit.time_of_impact;
            let below = collider.compute_aabb().mins.y - 1.0;
            let up = Ray::new(Vector::new(x, below, z), Vector::new(0.0, 1.0, 0.0));
            let bottom = collider
                .shape()
                .cast_ray(collider.position(), &up, surface - below, true)
                .map_or(surface, |distance| (below + distance).min(surface));
            solids.push((surface, bottom, hit.normal.y));
        }
    }

    pub(crate) fn mesh_sensor(&self, owner: usize) -> Option<(Pose, SharedShape)> {
        self.mesh_colliders
            .iter()
            .filter(|slot| slot.owner == owner)
            .find_map(|slot| {
                let collider = self.world.colliders.get(slot.handle)?;
                collider
                    .is_sensor()
                    .then(|| (*collider.position(), collider.shared_shape().clone()))
            })
    }

    pub(crate) fn raycast(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        max_distance: f64,
        query: PhysicsQueryFilter,
        solid: bool,
    ) -> Result<Option<PhysicsHit>, String> {
        let dir = DVec3::from_array(direction);
        let len_sq = dir.length_squared();
        if !dir.is_finite() || !len_sq.is_finite() || len_sq <= 1e-12 {
            return Err("raycast direction must be finite and non-zero".into());
        }
        if !origin.iter().all(|v| v.is_finite()) || !max_distance.is_finite() || max_distance <= 0.0
        {
            return Err("raycast requires finite origin and positive max_distance".into());
        }
        let unit = dir / len_sq.sqrt();
        let ray = Ray::new(
            Vector::from_array(origin),
            Vector::from_array(unit.to_array()),
        );
        let predicate = |_, collider: &rapier3d_f64::geometry::Collider| query.allows(collider);
        let filter = query.rapier_filter(&predicate);
        let Some((handle, hit)) =
            self.queries(filter)
                .cast_ray_and_get_normal(&ray, max_distance, solid)
        else {
            return Ok(None);
        };
        let point = ray.point_at(hit.time_of_impact);
        let collider = self.world.colliders.get(handle);
        let owner_index = self
            .collider_to_owner
            .get(&handle)
            .copied()
            .or_else(|| collider.map(|c| c.user_data as usize))
            .unwrap_or(0);
        Ok(Some(PhysicsHit {
            owner_index,
            distance: hit.time_of_impact,
            point: [point.x, point.y, point.z],
            normal: [hit.normal.x, hit.normal.y, hit.normal.z],
            is_sensor: collider.is_some_and(|c| c.is_sensor()),
        }))
    }

    pub(crate) fn shapecast(
        &self,
        spec: CastShapeSpec,
        origin: [f64; 3],
        direction: [f64; 3],
        max_distance: f64,
        query: PhysicsQueryFilter,
    ) -> Result<Option<PhysicsHit>, String> {
        let dir = DVec3::from_array(direction);
        let len_sq = dir.length_squared();
        if !dir.is_finite() || !len_sq.is_finite() || len_sq <= 1e-12 {
            return Err("shapecast direction must be finite and non-zero".into());
        }
        if !origin.iter().all(|v| v.is_finite()) || !max_distance.is_finite() || max_distance <= 0.0
        {
            return Err("shapecast requires finite origin and positive max_distance".into());
        }
        let unit = dir / len_sq.sqrt();
        let (pose, shape_box) = overlap::query_shape(spec, origin, "shapecast")?;

        let predicate = |_, collider: &rapier3d_f64::geometry::Collider| query.allows(collider);
        let filter = query.rapier_filter(&predicate);
        let options = ShapeCastOptions {
            max_time_of_impact: max_distance,
            target_distance: 0.0,
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
        };
        let Some((handle, hit)) = self.queries(filter).cast_shape(
            &pose,
            Vector::from_array(unit.to_array()),
            shape_box.as_ref(),
            options,
        ) else {
            return Ok(None);
        };
        let world_point = pose.transform_point(hit.witness2);
        let world_normal = pose.transform_vector(hit.normal2);
        let collider = self.world.colliders.get(handle);
        let owner_index = self
            .collider_to_owner
            .get(&handle)
            .copied()
            .or_else(|| collider.map(|c| c.user_data as usize))
            .unwrap_or(0);
        Ok(Some(PhysicsHit {
            owner_index,
            distance: hit.time_of_impact,
            point: [world_point.x, world_point.y, world_point.z],
            normal: [world_normal.x, world_normal.y, world_normal.z],
            is_sensor: collider.is_some_and(|c| c.is_sensor()),
        }))
    }

    pub(crate) fn move_character(
        &self,
        component_id: &str,
        owner_world_pos: [f64; 3],
        owner_world_rot: [f64; 4],
        desired_delta: [f64; 3],
        dt: f64,
    ) -> Result<CharacterMoveResult, String> {
        self.move_character_past(
            component_id,
            owner_world_pos,
            owner_world_rot,
            desired_delta,
            dt,
            None,
        )
    }

    /// `move_character`; with `past`, going through the colliders that names
    /// and through no one-way collider the character is dropping from.
    fn move_character_past(
        &self,
        component_id: &str,
        owner_world_pos: [f64; 3],
        owner_world_rot: [f64; 4],
        desired_delta: [f64; 3],
        dt: f64,
        past: Option<&dyn Fn(&rapier3d_f64::geometry::Collider) -> bool>,
    ) -> Result<CharacterMoveResult, String> {
        let Some(&slot_idx) = self.component_to_cc.get(component_id) else {
            return Err(format!("unknown CharacterController {component_id}"));
        };
        let slot = &self.cc_slots[slot_idx];
        if dt == 0.0 {
            return Ok(CharacterMoveResult {
                delta: [0.0; 3],
                next_world_translation: owner_world_pos,
                grounded: slot.grounded,
                is_sliding: slot.is_sliding,
                hit_owners: Vec::new(),
                collisions: Vec::new(),
            });
        }
        let capsule = Capsule::new_y(slot.half_height, slot.radius);
        let rot_q = DQuat::from_array(owner_world_rot).normalize();
        let center_world =
            DVec3::from_array(owner_world_pos) + rot_q * DVec3::from_array(slot.offset);
        let capsule_pose = Pose::from_parts(
            Vector::from_array(center_world.to_array()),
            Rotation::from_array(rot_q.to_array()),
        );
        let filter = QueryFilter::default()
            .exclude_rigid_body(slot.body_handle)
            .exclude_collider(slot.collider_handle)
            .groups(self.world.colliders[slot.collider_handle].collision_groups())
            .exclude_sensors();
        let character = one_way::CharacterShape {
            center: center_world,
            axis: rot_q * DVec3::Y,
            radius: slot.radius,
            half_height: slot.half_height,
            dropping: past.is_none() && self.is_dropping(component_id),
        };
        let platforms = |handle: ColliderHandle, collider: &rapier3d_f64::geometry::Collider| {
            !past.is_some_and(|past| past(collider))
                && self.character_blocked_by(handle, collider, character)
                && !self.own_loose(slot.collider_handle, handle)
        };
        // Without one-way colliders and loose bones the query is unchanged.
        let filter = if self.one_way.is_empty() && past.is_none() && !self.has_loose() {
            filter
        } else {
            filter.predicate(&platforms)
        };
        let queries = self.queries(filter);
        let mut collisions = Vec::new();
        let effective = slot.controller.move_shape(
            dt,
            &queries,
            &capsule,
            &capsule_pose,
            Vector::from_array(desired_delta),
            |collision| collisions.push(collision),
        );
        let mut hit_owners = Vec::new();
        for col in &collisions {
            if let Some(&owner) = self.collider_to_owner.get(&col.handle) {
                if !hit_owners.contains(&owner) {
                    hit_owners.push(owner);
                }
            }
        }
        let next_world = [
            owner_world_pos[0] + effective.translation.x,
            owner_world_pos[1] + effective.translation.y,
            owner_world_pos[2] + effective.translation.z,
        ];
        Ok(CharacterMoveResult {
            delta: [
                effective.translation.x as f32,
                effective.translation.y as f32,
                effective.translation.z as f32,
            ],
            next_world_translation: next_world,
            grounded: effective.grounded,
            is_sliding: effective.is_sliding_down_slope,
            hit_owners,
            collisions,
        })
    }

    pub(super) fn commit_character_moves(&mut self, writes: &[CharacterMoveWrite], dt: f64) {
        for write in writes {
            let Some(&slot_idx) = self.component_to_cc.get(&write.component_id) else {
                continue;
            };
            let body_handle;
            let collider_handle;
            let capsule;
            let controller;
            {
                let slot = &mut self.cc_slots[slot_idx];
                slot.grounded = write.grounded;
                slot.is_sliding = write.is_sliding;
                body_handle = slot.body_handle;
                collider_handle = slot.collider_handle;
                capsule = Capsule::new_y(slot.half_height, slot.radius);
                controller = slot.controller;
            }
            if !write.collisions.is_empty() {
                let filter = QueryFilter::default()
                    .exclude_rigid_body(body_handle)
                    .exclude_collider(collider_handle)
                    .groups(self.world.colliders[collider_handle].collision_groups())
                    .exclude_sensors();
                let broad_phase = self
                    .initial_queries
                    .as_ref()
                    .unwrap_or(&self.world.broad_phase);
                let mut queries = broad_phase.as_query_pipeline_mut(
                    self.world.narrow_phase.query_dispatcher(),
                    &mut self.world.bodies,
                    &mut self.world.colliders,
                    filter,
                );
                controller.solve_character_collision_impulses(
                    dt,
                    &mut queries,
                    &capsule,
                    1.0,
                    &write.collisions,
                );
            }
            if let Some(body) = self.world.bodies.get_mut(body_handle) {
                body.set_next_kinematic_position(Pose::from_parts(
                    Vector::from_array(write.world_translation),
                    Rotation::from_array(write.world_rotation),
                ));
                body.wake_up(true);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    /// The next population's world. `made_ready` holds shapes cooked beside
    /// the game.
    pub(crate) fn rebuild_preserving_velocities(
        previous: Option<&Self>,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        colliders: &[ComponentColliderSlot],
        meshes: &CollisionMeshes,
        fixed_dt: f64,
        collect_events: bool,
        layers: CollisionLayers<'_>,
        made_ready: &[&CookedShapes],
    ) -> Result<Option<Self>, Diagnostic> {
        let known: Vec<_> = previous
            .map(|previous| &*previous.cooked)
            .into_iter()
            .chain(made_ready.iter().copied())
            .collect();
        let Some(mut next) = Self::build_or_empty(
            scene,
            hierarchy,
            local,
            world_matrices,
            world_rotations,
            colliders,
            meshes,
            fixed_dt,
            collect_events,
            layers,
            previous
                .is_some_and(|previous| previous.has_broken_joints() || previous.holds_breaks()),
            &known,
        )?
        else {
            return Ok(None);
        };
        if let Some(prev) = previous {
            next.adopt_joint_motors(prev);
            next.adopt_joint_breaks(prev);
            next.adopt_breaks(prev);
            next.adopt_force_volumes(prev);
            let velocities: BTreeMap<String, ([f32; 3], [f32; 3])> = next
                .body_slots
                .iter()
                .filter_map(|slot| {
                    prev.component_velocities(&slot.component_id)
                        .map(|velocity| (slot.component_id.clone(), velocity))
                })
                .collect();
            next.set_component_velocities(&velocities);
            for slot in &mut next.cc_slots {
                if let Some(&prev_idx) = prev.component_to_cc.get(&slot.component_id) {
                    slot.grounded = prev.cc_slots[prev_idx].grounded;
                    slot.is_sliding = prev.cc_slots[prev_idx].is_sliding;
                }
            }
            next.adopt_driven(prev);
            next.adopt_loose(prev, hierarchy);
            next.adopt_vehicles(prev);
            next.one_way.adopt(&prev.one_way);
            next.pending_events = prev.pending_events.clone();
            next.retain_allowed_events(scene, layers);
        }
        Ok(Some(next))
    }

    /// Give moving bodies these velocities, by Rigid Body component ID,
    /// within their locked axes. Static bodies and unknown IDs are skipped.
    pub(crate) fn set_component_velocities(
        &mut self,
        velocities: &BTreeMap<String, ([f32; 3], [f32; 3])>,
    ) {
        for slot in &self.body_slots {
            if slot.body_type == RigidBodyType::Static {
                continue;
            }
            let Some((linvel, angvel)) = velocities.get(&slot.component_id) else {
                continue;
            };
            let Some(body) = self.world.bodies.get_mut(slot.handle) else {
                continue;
            };
            let axes = body.locked_axes();
            let vector =
                |v: &[f32; 3]| Vector::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2]));
            body.set_linvel(
                super::physics_lock::mask_linear(axes, vector(linvel)),
                false,
            );
            body.set_angvel(
                super::physics_lock::mask_angular(axes, vector(angvel)),
                false,
            );
        }
    }

    pub(crate) fn component_velocities(&self, component_id: &str) -> Option<([f32; 3], [f32; 3])> {
        let &slot_idx = self.component_to_body.get(component_id)?;
        let slot = &self.body_slots[slot_idx];
        let body = self.world.bodies.get(slot.handle)?;
        let lv = body.linvel();
        let av = body.angvel();
        Some((
            [lv.x as f32, lv.y as f32, lv.z as f32],
            [av.x as f32, av.y as f32, av.z as f32],
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_modified_owners(
        &mut self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        local: &[Transform],
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        colliders: &[ComponentColliderSlot],
        meshes: &CollisionMeshes,
        changed_owners: &[usize],
    ) -> Result<(), Diagnostic> {
        if changed_owners.is_empty() {
            return Ok(());
        }
        let mut ground_changed = false;
        for &owner_index in changed_owners {
            if let Some(Some(slot_idx)) = self.owner_to_body.get(owner_index) {
                let slot = &self.body_slots[*slot_idx];
                // Its Joint takes it along.
                if slot.loose {
                    continue;
                }
                let pose =
                    pose_from_world(world_matrices[owner_index], world_rotations[owner_index])
                        .map_err(|msg| {
                            Diagnostic::plain(
                                DiagnosticCode::InvalidOutput,
                                Phase::Commit,
                                &format!("{}: {msg}", scene.objects[owner_index].id),
                            )
                        })?;
                if let Some(body) = self.world.bodies.get_mut(slot.handle) {
                    match slot.body_type {
                        RigidBodyType::Kinematic => body.set_next_kinematic_position(pose),
                        RigidBodyType::Dynamic if slot.driven => {
                            body.set_next_kinematic_position(pose);
                        }
                        RigidBodyType::Dynamic => body.set_position(pose, true),
                        RigidBodyType::Static => {
                            body.set_position(pose, true);
                            ground_changed |= !self.nav_skip[owner_index];
                        }
                    }
                }
            }
            for static_slot in &mut self.static_colliders {
                if static_slot.owner_index == owner_index {
                    if let Some(slot) = colliders
                        .get(static_slot.collider_index)
                        .filter(|c| c.owner_index == owner_index)
                    {
                        let collider_transform = world_collider_transform(
                            &local[owner_index],
                            world_matrices[owner_index],
                            world_rotations[owner_index],
                            hierarchy.parents[owner_index].is_some(),
                        )
                        .map_err(|msg| {
                            Diagnostic::plain(DiagnosticCode::InvalidOutput, Phase::Commit, &msg)
                        })?;
                        if let Ok(Some(resolved)) = slot.collider.resolve(&collider_transform) {
                            if let Some(collider) = self.world.colliders.get_mut(static_slot.handle)
                            {
                                let pose = Pose::from_parts(
                                    Vector::from_array(resolved.center),
                                    Rotation::from_array(resolved.rotation),
                                );
                                if let Some(parent) = static_slot.parent_body {
                                    let body = pose_from_world(
                                        world_matrices[parent],
                                        world_rotations[parent],
                                    )
                                    .map_err(|msg| {
                                        Diagnostic::plain(
                                            DiagnosticCode::InvalidOutput,
                                            Phase::Commit,
                                            &msg,
                                        )
                                    })?;
                                    collider.set_position_wrt_parent(body.inverse() * pose);
                                } else {
                                    collider.set_position(pose);
                                }
                                if *static_slot.shape != resolved.shape {
                                    if let Some(shape) = primitive_shape(&resolved.shape) {
                                        collider.set_shape(shape);
                                        *static_slot.shape = resolved.shape;
                                    }
                                }
                                ground_changed |=
                                    !collider.is_sensor() && !self.nav_skip[owner_index];
                            }
                        }
                    }
                }
            }
            for cc in &self.cc_slots {
                if cc.owner_index == owner_index {
                    let pose =
                        pose_from_world(world_matrices[owner_index], world_rotations[owner_index])
                            .map_err(|msg| {
                                Diagnostic::plain(
                                    DiagnosticCode::InvalidOutput,
                                    Phase::Commit,
                                    &format!("{}: {msg}", scene.objects[owner_index].id),
                                )
                            })?;
                    if let Some(body) = self.world.bodies.get_mut(cc.body_handle) {
                        body.set_position(pose, true);
                    }
                }
            }
        }
        for slot in &mut self.mesh_colliders {
            // A Path Mesh changes with its points and its ground too.
            let remade = slot.path.as_mut().is_some_and(|(planned, made)| {
                if !changed_owners.iter().any(|&owner| planned.reads(owner)) {
                    return false;
                }
                let next = Arc::clone(&planned.made(world_matrices).mesh);
                !Arc::ptr_eq(&std::mem::replace(made, Arc::clone(&next)), &next)
            });
            if !remade && !changed_owners.contains(&slot.owner) {
                continue;
            }
            let (pose, basis) = mesh_pose_and_transform(
                world_matrices[slot.owner],
                world_rotations[slot.owner],
                slot.offset,
            );
            let Some(collider) = self.world.colliders.get_mut(slot.handle) else {
                continue;
            };
            if remade || !slot.basis.abs_diff_eq(basis, 1.0e-8) {
                let mesh = slot
                    .path
                    .as_ref()
                    .map(|(_, made)| made.as_ref())
                    .or_else(|| {
                        scene.objects[slot.owner]
                            .collider_geometry()
                            .and_then(|geometry| collider_mesh(geometry, meshes))
                    });
                let Some(shape) = mesh.and_then(|mesh| cook_mesh(mesh, basis, slot.convex)) else {
                    continue;
                };
                collider.set_shape(shape);
                slot.basis = basis;
            }
            let carried = |owner: usize| {
                self.owner_to_body[owner]
                    .is_some_and(|body| self.body_slots[body].body_type != RigidBodyType::Static)
            };
            ground_changed |= !collider.is_sensor()
                && !self.nav_skip[slot.owner]
                && !slot.parent_body.is_some_and(carried);
            if let Some(parent) = slot.parent_body {
                let body_pose = pose_from_world(world_matrices[parent], world_rotations[parent])
                    .map_err(|msg| {
                        Diagnostic::plain(DiagnosticCode::InvalidOutput, Phase::Commit, &msg)
                    })?;
                let relative = body_pose.inverse() * pose;
                if collider
                    .position_wrt_parent()
                    .is_none_or(|current| *current != relative)
                {
                    collider.set_position_wrt_parent(relative);
                }
            } else {
                collider.set_position(pose);
            }
        }
        if ground_changed {
            self.nav_version = next_nav_version();
        }
        if self.initial_queries.is_some() {
            self.initial_queries = Some(initial_query_phase(&mut self.world));
        } else if !self.has_simulation {
            self.world.detect_collisions(&(), &());
        }
        Ok(())
    }

    pub(crate) fn set_collider_material(&mut self, component_id: &str, surface: ColliderSurface) {
        let Some(&handle) = self.component_to_collider.get(component_id) else {
            return;
        };
        let Some(collider) = self.world.colliders.get_mut(handle) else {
            return;
        };
        let (friction, bounciness) = (f64::from(surface.friction), f64::from(surface.bounciness));
        let rules = (
            combine_rule(surface.friction_combine),
            combine_rule(surface.bounce_combine),
        );
        if (collider.friction(), collider.restitution()) == (friction, bounciness)
            && (
                collider.friction_combine_rule(),
                collider.restitution_combine_rule(),
            ) == rules
        {
            return;
        }
        collider.set_friction(friction);
        collider.set_restitution(bounciness);
        collider.set_friction_combine_rule(rules.0);
        collider.set_restitution_combine_rule(rules.1);
        // Invalidate Rapier's cached solver contacts while reusing the cooked geometry.
        collider.set_shape(collider.shared_shape().clone());
    }

    /// The velocity a joint's motor is driving at, when it has a motor.
    pub(crate) fn joint_motor_velocity(&self, component_id: &str) -> Option<f32> {
        self.motorized_joints
            .get(component_id)
            .map(|joint| joint.velocity)
    }

    /// Retarget joint motors from scripts and wake what they drive.
    pub(super) fn apply_joint_motor_writes(&mut self, writes: &[(String, f32)]) {
        for (component_id, velocity) in writes {
            let Some(motor) = self.motorized_joints.get_mut(component_id) else {
                continue;
            };
            motor.velocity = *velocity;
            let (handle, axis) = (motor.handle, motor.axis);
            if let Some(joint) = self.world.impulse_joints.get_mut(handle, true) {
                joint
                    .data
                    .set_motor_velocity(axis, -f64::from(*velocity), MOTOR_GAIN);
            }
        }
    }

    /// Carry script-set motor velocities over a rebuild of the world.
    fn adopt_joint_motors(&mut self, previous: &Self) {
        let carried: Vec<(String, f32)> = self
            .motorized_joints
            .keys()
            .filter_map(|id| Some((id.clone(), previous.joint_motor_velocity(id)?)))
            .collect();
        self.apply_joint_motor_writes(&carried);
    }

    /// Applies scripts' body writes. Writes to a body another game controls
    /// are dropped; returns those bodies' owner indices.
    pub(super) fn apply_lua_writes(
        &mut self,
        writes: &BTreeMap<String, RigidBodyWrite>,
    ) -> Vec<usize> {
        let mut ignored = Vec::new();
        for (component_id, write) in writes {
            let Some(&slot_idx) = self.component_to_body.get(component_id) else {
                continue;
            };
            let slot = &self.body_slots[slot_idx];
            if slot.driven {
                ignored.push(slot.owner_index);
                continue;
            }
            let handle = slot.handle;
            let Some(body) = self.world.bodies.get_mut(handle) else {
                continue;
            };
            let axes = body.locked_axes();
            if let Some(v) = write.velocity {
                body.set_linvel(
                    super::physics_lock::mask_linear(
                        axes,
                        Vector::new(f64::from(v[0]), f64::from(v[1]), f64::from(v[2])),
                    ),
                    true,
                );
            }
            if let Some(w) = write.angular_velocity {
                body.set_angvel(
                    super::physics_lock::mask_angular(
                        axes,
                        Vector::new(f64::from(w[0]), f64::from(w[1]), f64::from(w[2])),
                    ),
                    true,
                );
            }
            if write.has_force {
                let f = write.force_accum;
                body.add_force(Vector::new(f[0], f[1], f[2]), true);
                self.bodies_with_forces.push(handle);
            }
            if write.has_impulse {
                let j = write.impulse_accum;
                body.apply_impulse(Vector::new(j[0], j[1], j[2]), true);
            }
        }
        ignored
    }

    fn debug_shape(&self, scene: &ComponentScene, handle: ColliderHandle) -> Option<DebugShape> {
        let object = scene.objects.get(*self.collider_to_owner.get(&handle)?)?;
        let collider = self.world.colliders.get(handle)?;
        let component = object.components.iter().find(|component| {
            self.component_to_collider.get(&component.id) == Some(&handle)
                || self
                    .component_to_cc
                    .get(&component.id)
                    .is_some_and(|&idx| self.cc_slots[idx].collider_handle == handle)
        })?;
        if object.id.len().max(component.id.len()) > Snapshot::ID_LIMIT {
            return None;
        }
        Some(DebugShape {
            object: object.id.clone(),
            component: component.id.clone(),
            layer: collider
                .collision_groups()
                .memberships
                .bits()
                .trailing_zeros() as u8,
            is_sensor: collider.is_sensor(),
        })
    }

    fn debug_pair(
        &self,
        scene: &ComponentScene,
        handles: [ColliderHandle; 2],
    ) -> Option<[DebugShape; 2]> {
        Some([
            self.debug_shape(scene, handles[0])?,
            self.debug_shape(scene, handles[1])?,
        ])
    }

    fn debug_groups_match(&self, handles: [ColliderHandle; 2]) -> bool {
        let [Some(a), Some(b)] = handles.map(|handle| self.world.colliders.get(handle)) else {
            return false;
        };
        a.is_enabled() && b.is_enabled() && a.collision_groups().test(b.collision_groups())
    }

    pub(super) fn debug_sweeps(
        &self,
        scene: &ComponentScene,
        writes: &[CharacterMoveWrite],
    ) -> (Vec<Contact>, bool) {
        let mut sweeps = Vec::new();
        let mut truncated = false;
        let mut scanned = 0;
        for write in writes {
            for collision in &write.collisions {
                if scanned == Snapshot::SCAN_LIMIT || sweeps.len() == Snapshot::CATEGORY_LIMIT {
                    return (sweeps, true);
                }
                scanned += 1;
                let Some(&slot) = self.component_to_cc.get(&write.component_id) else {
                    continue;
                };
                let handles = [self.cc_slots[slot].collider_handle, collision.handle];
                if !self.debug_groups_match(handles) {
                    continue;
                }
                let Some(shapes) = self.debug_pair(scene, handles) else {
                    truncated = true;
                    continue;
                };
                sweeps.push(Contact {
                    shapes,
                    point: collision.hit.witness1.to_array(),
                    normal: collision.hit.normal1.to_array(),
                });
            }
        }
        (sweeps, truncated)
    }

    pub(super) fn debug_snapshot(
        &self,
        scene: &ComponentScene,
        layers: CollisionLayers<'_>,
        snapshot: &mut Snapshot,
    ) {
        snapshot.sweeps.retain_mut(|sweep| {
            let handles = sweep.shapes.each_ref().map(|shape| {
                self.component_to_collider
                    .get(&shape.component)
                    .copied()
                    .or_else(|| {
                        self.component_to_cc
                            .get(&shape.component)
                            .map(|&slot| self.cc_slots[slot].collider_handle)
                    })
            });
            let [Some(a), Some(b)] = handles else {
                return false;
            };
            if !self.debug_groups_match([a, b]) {
                return false;
            }
            let Some(shapes) = self.debug_pair(scene, [a, b]) else {
                return false;
            };
            if shapes
                .iter()
                .zip(&sweep.shapes)
                .any(|(new, old)| new.object != old.object)
            {
                return false;
            }
            sweep.shapes = shapes;
            true
        });
        for (index, pair) in self.world.narrow_phase.contact_pairs().enumerate() {
            if index == Snapshot::SCAN_LIMIT || snapshot.contacts.len() == Snapshot::CONTACT_LIMIT {
                snapshot.truncated = true;
                break;
            }
            let handles = [pair.collider1, pair.collider2];
            if !pair.has_any_active_contact() || !self.debug_groups_match(handles) {
                continue;
            }
            let Some((manifold, contact)) = pair.find_deepest_contact() else {
                continue;
            };
            let [a, b] = handles.map(|handle| &self.world.colliders[handle]);
            let point_a = manifold.subshape_pos1().prepend_to(a.position()) * contact.local_p1;
            let point_b = manifold.subshape_pos2().prepend_to(b.position()) * contact.local_p2;
            let Some(mut shapes) = self.debug_pair(scene, handles) else {
                snapshot.truncated = true;
                continue;
            };
            let receives = |collider: &rapier3d_f64::geometry::Collider| {
                collider
                    .parent()
                    .and_then(|handle| self.world.bodies.get(handle))
                    .is_some_and(|body| !body.is_fixed())
            };
            let normal = if receives(b) && !receives(a) {
                shapes.swap(0, 1);
                manifold.data.normal
            } else {
                -manifold.data.normal
            };
            snapshot.contacts.push(Contact {
                shapes,
                point: ((point_a + point_b) * 0.5).to_array(),
                normal: normal.to_array(),
            });
        }
        for (index, (a, b, intersecting)) in
            self.world.narrow_phase.intersection_pairs().enumerate()
        {
            if index == Snapshot::SCAN_LIMIT || snapshot.sensors.len() == Snapshot::CATEGORY_LIMIT {
                snapshot.truncated = true;
                break;
            }
            if !intersecting || !self.debug_groups_match([a, b]) {
                continue;
            }
            let [ca, cb] = [a, b].map(|handle| &self.world.colliders[handle]);
            let center = match (ca.is_sensor(), cb.is_sensor()) {
                (true, true) => (ca.translation() + cb.translation()) * 0.5,
                (true, false) => ca.translation(),
                (false, true) => cb.translation(),
                (false, false) => continue,
            };
            let Some(shapes) = self.debug_pair(scene, [a, b]) else {
                snapshot.truncated = true;
                continue;
            };
            snapshot.sensors.push(Sensor {
                shapes,
                center: center.to_array(),
            });
        }
        for (index, (_, joint)) in self.world.impulse_joints.iter().enumerate() {
            if index == Snapshot::SCAN_LIMIT || snapshot.joints.len() == Snapshot::CATEGORY_LIMIT {
                snapshot.truncated = true;
                break;
            }
            let [Some(a), Some(b)] =
                [joint.body1(), joint.body2()].map(|h| self.world.bodies.get(h))
            else {
                continue;
            };
            if !joint.data.is_enabled() || !a.is_enabled() || !b.is_enabled() {
                continue;
            }
            let owner = &scene.objects[(joint.data.user_data >> 64) as usize];
            let component = &owner.components[joint.data.user_data as u64 as usize];
            let Component::Joint { kind, .. } = &component.kind else {
                continue;
            };
            let connected = (b.user_data as usize)
                .checked_sub(1)
                .and_then(|idx| scene.objects.get(idx));
            if [
                Some(owner.id.as_str()),
                Some(component.id.as_str()),
                connected.map(|object| object.id.as_str()),
            ]
            .into_iter()
            .flatten()
            .any(|id| id.len() > Snapshot::ID_LIMIT)
            {
                snapshot.truncated = true;
                continue;
            }
            snapshot.joints.push(Joint {
                owner: owner.id.clone(),
                connected: connected.map(|object| object.id.clone()),
                component: component.id.clone(),
                layers: [
                    Some(layers.effective_layer(owner)),
                    connected.map(|object| layers.effective_layer(object)),
                ],
                anchors: [
                    (*a.position() * joint.data.local_anchor1()).to_array(),
                    (*b.position() * joint.data.local_anchor2()).to_array(),
                ],
                axis: matches!(kind, JointKind::Hinge | JointKind::Slider)
                    .then(|| (*a.rotation() * joint.data.local_axis1()).to_array()),
            });
        }
        if self.debug_wheels(scene, &mut snapshot.wheels) {
            snapshot.truncated = true;
        }
    }

    pub(crate) fn step(&mut self, dt: f64) {
        self.initial_queries = None;
        self.world.integration_parameters.dt = dt;
        let joints = self
            .measures_joints()
            .then(|| self.joint_bodies_before(self.joint_breaks.loaded()));
        let breakables = self.has_breakables().then(|| self.breakables_before());
        if self.collect_events {
            let collector = EventCollector(Mutex::new(Vec::new()));
            self.step_world(&collector);
            let mut raw = collector
                .0
                .into_inner()
                .expect("single-threaded event collector");
            self.settle_carried_contacts(&mut raw);
            if !raw.is_empty() {
                let mut seen = HashSet::with_capacity(raw.len());
                for (ev, mut contact) in raw {
                    if self.pending_events.len() >= MAX_CONTACT_EVENTS_PER_STEP {
                        break;
                    }
                    let Some(&owner1) = self.collider_to_owner.get(&ev.collider1()) else {
                        continue;
                    };
                    let Some(&owner2) = self.collider_to_owner.get(&ev.collider2()) else {
                        continue;
                    };
                    let collider1 = &self.world.colliders[ev.collider1()];
                    let collider2 = &self.world.colliders[ev.collider2()];
                    if owner1 == owner2
                        || !collider1
                            .collision_groups()
                            .test(collider2.collision_groups())
                    {
                        continue;
                    }
                    let kind = match (ev.started(), ev.sensor()) {
                        (true, false) => ContactEventKind::CollisionEnter,
                        (false, false) => ContactEventKind::CollisionExit,
                        (true, true) => ContactEventKind::TriggerEnter,
                        (false, true) => ContactEventKind::TriggerExit,
                    };
                    let (a, b) = if owner1 < owner2 {
                        (owner1, owner2)
                    } else {
                        (owner2, owner1)
                    };
                    if seen.insert((a, b, kind)) {
                        if let Some(contact) = &mut contact {
                            if let Some(pair) = self
                                .world
                                .narrow_phase
                                .contact_pair(ev.collider1(), ev.collider2())
                            {
                                contact.impulse =
                                    contact.impulse.max(pair.total_impulse_magnitude());
                            }
                            if a != owner1 {
                                contact.normal = contact.normal.map(|axis| -axis);
                            }
                        }
                        self.pending_events.push(PhysicsContactEvent {
                            owner_a: a,
                            owner_b: b,
                            kind,
                            contact,
                        });
                    }
                }
            }
        } else {
            self.step_world(&());
        }
        if let Some(before) = joints {
            self.break_joints(&before, dt);
        }
        if let Some(before) = breakables {
            self.find_breaks(&before);
        }
        if !self.bodies_with_forces.is_empty() {
            for handle in self.bodies_with_forces.drain(..) {
                if let Some(body) = self.world.bodies.get_mut(handle) {
                    body.reset_forces(false);
                    // Water adds torque too; without this it piled up tick
                    // after tick.
                    body.reset_torques(false);
                }
            }
        }
    }

    /// `lost`, when given, takes the bodies that left the world, which stay
    /// where they were; without it one is an error.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_back_transforms(
        &self,
        hierarchy: &ObjectHierarchy,
        world_matrices: &[DMat4],
        world_rotations: &[DQuat],
        committed: &[Transform],
        staged: &mut Option<Vec<Transform>>,
        clone_committed: impl FnOnce(&[Transform]) -> Vec<Transform>,
        mut lost: Option<&mut Vec<usize>>,
    ) -> Result<bool, Diagnostic> {
        let mut clone_fn = Some(clone_committed);
        let mut changed = false;
        // Body slots are in hierarchy order, so a parent body is written back
        // before its children and they are posed from its new pose.
        let mut posed = self
            .poses_chains()
            .then(|| vec![None; world_matrices.len()]);
        for slot in &self.body_slots {
            if !slot.simulated() {
                continue;
            }
            let Some(body) = self.world.bodies.get(slot.handle) else {
                continue;
            };
            let owner = slot.owner_index;
            let body_pos = body.translation();
            let body_rot = body.rotation();
            let world_tr = DVec3::new(body_pos.x, body_pos.y, body_pos.z);
            let world_q =
                DQuat::from_xyzw(body_rot.x, body_rot.y, body_rot.z, body_rot.w).normalize();
            if !world_tr.is_finite() || !world_q.is_finite() {
                if let Some(lost) = lost.as_deref_mut() {
                    lost.push(owner);
                    continue;
                }
                return Err(Diagnostic::plain(
                    DiagnosticCode::InvalidOutput,
                    Phase::Commit,
                    "rigid body produced non-finite transform",
                ));
            }
            let current_pose = &staged.as_deref().unwrap_or(committed)[owner];
            let parent_frame = hierarchy.parents[owner].map(|parent| match posed.as_mut() {
                Some(posed) => {
                    let (matrix, rotation, _) = ragdoll::posed_frame(
                        posed,
                        parent,
                        &hierarchy.parents,
                        world_matrices,
                        world_rotations,
                        staged.as_deref().unwrap_or(committed),
                    );
                    (matrix, rotation)
                }
                None => (world_matrices[parent], world_rotations[parent].normalize()),
            });
            let (local_tr, local_rot) = match parent_frame {
                None => (world_tr, world_q),
                Some((parent_mat, parent_rot)) => {
                    let inv_parent = parent_mat.inverse();
                    let tr = inv_parent.transform_point3(world_tr);
                    let rot = (parent_rot.inverse() * world_q).normalize();
                    (tr, rot)
                }
            };
            let (rz, ry, rx) = local_rot.to_euler(EulerRot::ZYX);
            let next_pose = Transform {
                translation: [local_tr.x as f32, local_tr.y as f32, local_tr.z as f32],
                rotation: [rx as f32, ry as f32, rz as f32],
                scale: current_pose.scale,
            };
            if let Some(lost) = lost.as_deref_mut() {
                if next_pose.validate().is_err() {
                    lost.push(owner);
                    continue;
                }
            }
            if let Some(posed) = posed.as_mut() {
                let (matrix, rotation) = parent_frame.unwrap_or((DMat4::IDENTITY, DQuat::IDENTITY));
                posed[owner] = Some((
                    matrix * next_pose.affine_matrix(),
                    (rotation * super::two_bone_ik::rotation_of(&next_pose)).normalize(),
                    true,
                ));
            }
            if !same_transform(current_pose, &next_pose) {
                next_pose.validate().map_err(|err| {
                    Diagnostic::plain(
                        DiagnosticCode::InvalidOutput,
                        Phase::Commit,
                        &format!("rigid body transform out of range: {err}"),
                    )
                })?;
                let target =
                    staged.get_or_insert_with(|| clone_fn.take().expect("clone once")(committed));
                target[owner] = next_pose;
                changed = true;
            }
        }
        Ok(changed)
    }
}

// The first Lua callbacks query authored poses before the first solver step.
// A separate broad phase lets that step still discover every initial pair.
fn initial_query_phase(world: &mut PhysicsWorld) -> DefaultBroadPhase {
    world
        .bodies
        .propagate_modified_body_positions_to_colliders(&mut world.colliders);
    let colliders: Vec<_> = world.colliders.iter().map(|(handle, _)| handle).collect();
    let mut query_phase = DefaultBroadPhase::new();
    query_phase.update(
        &world.integration_parameters,
        &world.colliders,
        &world.bodies,
        &colliders,
        &[],
        &mut Vec::new(),
    );
    query_phase
}

fn build_generic_joint(j: &JointAuthoring) -> GenericJoint {
    let a1 = Vector::new(
        f64::from(j.anchor[0]),
        f64::from(j.anchor[1]),
        f64::from(j.anchor[2]),
    );
    let a2 = Vector::new(
        f64::from(j.connected_anchor[0]),
        f64::from(j.connected_anchor[1]),
        f64::from(j.connected_anchor[2]),
    );
    let ax = DVec3::new(
        f64::from(j.axis[0]),
        f64::from(j.axis[1]),
        f64::from(j.axis[2]),
    )
    .normalize_or(DVec3::Y);
    let unit_axis = Vector::new(ax.x, ax.y, ax.z);
    let mut joint: GenericJoint = match j.kind {
        JointKind::Fixed => FixedJointBuilder::new()
            .local_anchor1(a1)
            .local_anchor2(a2)
            .into(),
        JointKind::Hinge => {
            let mut b = RevoluteJointBuilder::new(unit_axis)
                .local_anchor1(a1)
                .local_anchor2(a2);
            if let Some([min, max]) = j.limits {
                // Rapier measures the connected body against the owner; the file
                // measures the owner, so the range flips.
                b = b.limits([-f64::from(max), -f64::from(min)]);
            }
            b.into()
        }
        JointKind::Slider => {
            let mut b = PrismaticJointBuilder::new(unit_axis)
                .local_anchor1(a1)
                .local_anchor2(a2);
            if let Some([min, max]) = j.limits {
                // Rapier measures the connected body against the owner; the file
                // measures the owner, so the range flips.
                b = b.limits([-f64::from(max), -f64::from(min)]);
            }
            b.into()
        }
        JointKind::Ball => {
            let mut b = SphericalJointBuilder::new()
                .local_anchor1(a1)
                .local_anchor2(a2);
            if let Some([min, max]) = j.limits {
                // Each turn about the joint's axes stays in range, measured
                // from the authored pose (see `ragdoll`), flipped as for a hinge.
                let range = [-f64::from(max), -f64::from(min)];
                for axis in [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ] {
                    b = b.limits(axis, range);
                }
            }
            b.into()
        }
        JointKind::Spring => SpringJointBuilder::new(
            f64::from(j.rest_length),
            f64::from(j.stiffness),
            f64::from(j.damping),
        )
        .local_anchor1(a1)
        .local_anchor2(a2)
        .into(),
    };
    joint.set_contacts_enabled(j.collide_connected);
    if let (Some(motor), Some(axis)) = (j.motor, motor_axis(j.kind)) {
        joint.set_motor_velocity(axis, -f64::from(motor.target_velocity), MOTOR_GAIN);
        joint.set_motor_max_force(axis, f64::from(motor.max_force));
    }
    joint
}

#[path = "physics_breakable.rs"]
pub(crate) mod breakable;
#[path = "physics_carry.rs"]
mod carry;
#[path = "physics_force_volume.rs"]
pub(crate) mod force_volume;
#[path = "physics_ground.rs"]
mod ground;
#[path = "physics_joint_break.rs"]
pub(crate) mod joint_break;
#[path = "physics_joint_load.rs"]
mod joint_load;
#[path = "physics_loose.rs"]
pub(crate) mod loose;
#[path = "physics_net.rs"]
mod net;
#[path = "physics_one_way.rs"]
pub(crate) mod one_way;
#[path = "physics_overlap.rs"]
pub(crate) mod overlap;
#[path = "physics_predict.rs"]
pub(crate) mod predict;
#[path = "physics_ragdoll.rs"]
pub(crate) mod ragdoll;
#[path = "physics_sound.rs"]
mod sound;
#[path = "physics_ui.rs"]
mod ui;
#[path = "physics_vehicle.rs"]
pub(crate) mod vehicle;
#[path = "physics_water.rs"]
mod water;
#[path = "physics_wind.rs"]
mod wind;
pub(crate) use net::BodyVelocity;

#[cfg(test)]
#[path = "audio_occlusion_tests.rs"]
mod audio_occlusion_tests;
#[cfg(test)]
#[path = "physics_material_tests.rs"]
mod material_tests;
#[cfg(test)]
#[path = "physics_mesh_tests.rs"]
mod mesh_tests;
#[cfg(test)]
#[path = "physics_one_way_tests.rs"]
mod one_way_tests;
#[cfg(test)]
#[path = "physics_overlap_tests.rs"]
mod overlap_tests;

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::BTreeMap;
    use std::time::Instant;

    use rot_scene::component_scene::{
        Component, ComponentInstance, ComponentScene, Geometry, ObjectNode, ScriptFile,
        ScriptMovement,
    };
    use rot_scene::input::ActionMap;
    use rot_scene::{
        BehaviorBinding, BindingTarget, ColliderRole, ColliderShape, DisplayProfile, JointKind,
        RigidBodyType, Transform,
    };

    use crate::{Engine, Limits, LiveComponentPatch};

    pub(crate) fn base_scene() -> ComponentScene {
        ComponentScene {
            folders: Default::default(),
            id: "physics-test".into(),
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
            actions: ActionMap::new(),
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

    pub(crate) fn box_object(
        id: &str,
        translation: [f32; 3],
        half_extents: [f32; 3],
        body: Option<ComponentInstance>,
    ) -> ObjectNode {
        let mut components = vec![
            ComponentInstance {
                id: format!("{id}-mesh"),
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
            ComponentInstance {
                id: format!("{id}-col"),
                enabled: true,
                kind: Component::Collider {
                    role: ColliderRole::Blocker,
                    offset: [0.0; 3],
                    shape: ColliderShape::Box { half_extents },
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                    material: None,
                },
            },
        ];
        if let Some(rb) = body {
            components.push(rb);
        }
        ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: id.into(),
            name: id.into(),
            enabled: true,
            parent: None,
            transform: Transform {
                translation,
                ..Default::default()
            },
            components,
        }
    }

    pub(crate) fn rb_component(id: &str, body_type: RigidBodyType) -> ComponentInstance {
        ComponentInstance {
            id: id.into(),
            enabled: true,
            kind: Component::RigidBody {
                body_type,
                mass: 1.0,
                linear_damping: 0.0,
                angular_damping: 0.05,
                gravity_scale: 1.0,
                lock_translation: [false; 3],
                lock_rotation: [false; 3],
                ccd: false,
                wind: 0.0,
            },
        }
    }

    #[test]
    fn dynamic_body_falls_under_gravity_and_lands_on_static_and_collider_floors() {
        for has_static_rb in [false, true] {
            let mut scene = base_scene();
            let floor_rb = has_static_rb.then(|| rb_component("floor-rb", RigidBodyType::Static));
            scene.objects.push(box_object(
                "floor",
                [0.0, -0.5, 0.0],
                [20.0, 0.5, 20.0],
                floor_rb,
            ));
            scene.objects.push(box_object(
                "box",
                [0.0, 3.0, 0.0],
                [0.5, 0.5, 0.5],
                Some(rb_component("box-rb", RigidBodyType::Dynamic)),
            ));

            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            for _ in 0..120 {
                engine.step(&mut runtime).unwrap();
            }
            let pos = runtime.object_translation("box").unwrap();
            assert!(
                pos[1] >= 0.45 && pos[1] <= 0.65,
                "expected box to rest near y=0.5 (floor top=0.0, static_rb={has_static_rb}), got {:?}",
                pos
            );
            let floor_pos = runtime.object_translation("floor").unwrap();
            assert_eq!(floor_pos, [0.0, -0.5, 0.0]);
        }
    }

    #[test]
    fn dynamic_bodies_collide_and_transfer_momentum() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, 0.0, 0.0]);
        scene.objects.push(box_object(
            "mover",
            [-3.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("mover-rb", RigidBodyType::Dynamic)),
        ));
        scene.objects.push(box_object(
            "target",
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("target-rb", RigidBodyType::Dynamic)),
        ));
        scene.script_files.insert(
            "push-src".into(),
            ScriptFile {
                asset_id: "push-src".into(),
                path: "Scripts/push.lua".into(),
                text: r#"return {
    on_start = function(o, props, host)
        local rb = host.self:component("RigidBody")
        rb:set_velocity({10, 0, 0})
    end,
}"#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "mover-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("mover".into()),
                    source_id: "push-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..45 {
            engine.step(&mut runtime).unwrap();
        }
        let target_x = runtime.object_translation("target").unwrap()[0];
        assert!(
            target_x > 0.5,
            "target must be pushed forward on +X after impact, got x={target_x}"
        );
    }

    #[test]
    fn collision_layers_live_matrix_and_object_edits_keep_velocity_and_filter_callbacks() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, 0.0, 0.0]);
        scene.objects.push(box_object(
            "mover",
            [-2.0, 0.0, 0.0],
            [0.25, 0.25, 0.25],
            Some(rb_component("mover-rb", RigidBodyType::Dynamic)),
        ));
        scene.objects.push(box_object(
            "target",
            [0.0, 0.0, 0.0],
            [0.25, 0.25, 0.25],
            Some(rb_component("target-rb", RigidBodyType::Dynamic)),
        ));
        let mut zone = box_object("zone", [-2.0, 0.0, 0.0], [0.5, 0.5, 0.5], None);
        if let Component::Collider { role, .. } = &mut zone.components[1].kind {
            *role = ColliderRole::Sensor;
        }
        scene.objects.push(zone);
        let mut physics = rot_scene::physics_settings::PhysicsSettings::default();
        physics.set_layer_name(31, Some("Obstacle".into())).unwrap();
        let obstacle = physics.assignment(31).unwrap();
        for object in &mut scene.objects[1..] {
            object.set_layer_assignment(obstacle);
        }
        scene.script_files.insert(
            "layer-script".into(),
            ScriptFile {
                asset_id: "layer-script".into(),
                path: "Scripts/layers.lua".into(),
                text: r#"return {
    on_start = function(o, props, host)
        host.self:component("RigidBody"):set_velocity({10, 0, 0})
    end,
    on_collision_enter = function(o, props, other, host) host.log("collision:" .. other.id) end,
    on_trigger_enter = function(o, props, other, host) host.log("trigger:" .. other.id) end,
    on_trigger_exit = function(o, props, other, host) host.log("exit:" .. other.id) end,
}"#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "mover-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("mover".into()),
                    source_id: "layer-script".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
        let reset = |engine: &mut Engine, settings| {
            let session =
                crate::SceneSession::new(vec![], scene.id.clone()).with_physics_settings(settings);
            engine
                .reset_component_with_session(&scene, 0, false, session)
                .unwrap()
        };
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = reset(&mut engine, physics.clone());
        engine.step(&mut runtime).unwrap();
        let rapier = runtime
            .component_world
            .as_ref()
            .unwrap()
            .physics
            .as_ref()
            .unwrap()
            .clone();
        assert!(rapier
            .borrow()
            .pending_events()
            .iter()
            .any(|event| event.kind == super::ContactEventKind::TriggerEnter));
        let before = rapier.borrow().component_velocities("mover-rb").unwrap();

        physics.set_collision(0, 31, false).unwrap();
        assert!(runtime.set_physics_settings(physics.clone()));
        assert_eq!(runtime.tick(), 1);
        assert_eq!(
            rapier.borrow().component_velocities("mover-rb").unwrap(),
            before
        );
        assert!(rapier.borrow().pending_events().is_empty());
        for _ in 0..30 {
            engine.step(&mut runtime).unwrap();
            assert!(runtime.script_logs.is_empty());
        }
        assert_eq!(runtime.object_translation("target").unwrap(), [0.0; 3]);
        assert!(runtime.object_translation("mover").unwrap()[0] > 1.0);

        let mut runtime = reset(&mut engine, physics);
        let mut authored = scene.clone();
        authored.objects[1].set_layer_assignment(Default::default());
        let patch = LiveComponentPatch::from_scene_diff(&scene, &authored).unwrap();
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        let mut collision = false;
        for _ in 0..30 {
            engine.step(&mut runtime).unwrap();
            collision |= runtime
                .script_logs
                .iter()
                .any(|log| log.message == "collision:target");
            assert!(runtime
                .script_logs
                .iter()
                .all(|log| !log.message.contains("zone")));
        }
        assert!(collision);
        assert!(runtime.object_translation("target").unwrap()[0] > 1.0);
    }

    #[test]
    fn kinematic_script_body_pushes_dynamic_body() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, 0.0, 0.0]);
        scene.objects.push(box_object(
            "pusher",
            [-2.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("pusher-rb", RigidBodyType::Kinematic)),
        ));
        scene.objects.push(box_object(
            "crate",
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
        ));
        scene.script_files.insert(
            "kin-src".into(),
            ScriptFile {
                asset_id: "kin-src".into(),
                path: "Scripts/kin.lua".into(),
                text: r#"return {
    on_update = function(o, props, dt, host)
        o.translation[1] = o.translation[1] + 5.0 * dt
    end,
}"#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "pusher-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("pusher".into()),
                    source_id: "kin-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..60 {
            engine.step(&mut runtime).unwrap();
        }
        let crate_x = runtime.object_translation("crate").unwrap()[0];
        assert!(
            crate_x > 1.5,
            "dynamic crate must be pushed past +1.5 by kinematic body, got {crate_x}"
        );
    }

    #[test]
    fn locked_axes_gravity_scale_damping_and_ccd_behave_as_authored() {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "thin_wall",
            [5.0, 0.0, 0.0],
            [0.05, 5.0, 5.0],
            Some(rb_component("wall-rb", RigidBodyType::Static)),
        ));
        // 1) Locked Y translation + zero gravity_scale: stays fixed on Y even under gravity.
        scene.objects.push(box_object(
            "locked",
            [0.0, 2.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(ComponentInstance {
                id: "locked-rb".into(),
                enabled: true,
                kind: Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    gravity_scale: 0.0,
                    lock_translation: [false, true, false],
                    lock_rotation: [true, true, true],
                    ccd: false,
                    wind: 0.0,
                },
            }),
        ));
        // 2) Negative gravity_scale rises up; damped rises slower than undamped.
        scene.objects.push(box_object(
            "buoyant",
            [0.0, 0.0, 2.0],
            [0.5, 0.5, 0.5],
            Some(ComponentInstance {
                id: "buoyant-rb".into(),
                enabled: true,
                kind: Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1.0,
                    linear_damping: 5.0,
                    angular_damping: 0.05,
                    gravity_scale: -1.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: false,
                    wind: 0.0,
                },
            }),
        ));
        // 3) High-speed CCD bullet hitting thin wall without tunneling through x=5.
        scene.objects.push(box_object(
            "bullet",
            [0.0, 0.0, 0.0],
            [0.2, 0.2, 0.2],
            Some(ComponentInstance {
                id: "bullet-rb".into(),
                enabled: true,
                kind: Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    gravity_scale: 0.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: true,
                    wind: 0.0,
                },
            }),
        ));
        scene.script_files.insert(
            "launch-src".into(),
            ScriptFile {
                asset_id: "launch-src".into(),
                path: "Scripts/launch.lua".into(),
                text: r#"return {
    on_start = function(o, props, host)
        host.self:component("RigidBody"):set_velocity({200, 0, 0})
    end,
}"#
                .into(),
            },
        );
        scene.objects[3].components.push(ComponentInstance {
            id: "bullet-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("bullet".into()),
                    source_id: "launch-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..10 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(runtime.object_translation("locked").unwrap()[1], 2.0);
        let buoyant_y = runtime.object_translation("buoyant").unwrap()[1];
        assert!(buoyant_y > 0.05, "buoyant must rise, got {buoyant_y}");
        let bullet_x = runtime.object_translation("bullet").unwrap()[0];
        assert!(
            bullet_x <= 5.0,
            "CCD bullet must stop against wall at x=5.0 instead of tunneling, got {bullet_x}"
        );
    }

    #[test]
    fn lua_rigid_body_handle_applies_single_tick_force_and_rolls_back_failed_ticks() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, 0.0, 0.0]);
        scene.objects.push(box_object(
            "actor",
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("actor-rb", RigidBodyType::Dynamic)),
        ));
        scene.script_files.insert(
            "ctrl-src".into(),
            ScriptFile {
                asset_id: "ctrl-src".into(),
                path: "Scripts/ctrl.lua".into(),
                text: r#"local ticks = 0
return {
    on_start = function(o, props, host)
        local rb = host.self:component("RigidBody")
        assert(rb.body_type == "dynamic")
        assert(rb.mass == 1.0)
        rb:add_impulse({6, 0, 0})
        local v = rb.velocity
        assert(#v == 3)
    end,
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local rb = host.self:component("RigidBody")
        if ticks == 1 then
            rb:add_force({0, 60, 0})
        elseif ticks == 3 then
            rb:set_angular_velocity({0, 4, 0})
            error("boom")
        end
    end,
}"#
                .into(),
            },
        );
        scene.objects[0].components.push(ComponentInstance {
            id: "actor-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("actor".into()),
                    source_id: "ctrl-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();

        // Tick 1: add_force({0, 60, 0}) on mass=1 -> vy should become ~1.0 (60 * 1/60), then reset after step.
        engine.step(&mut runtime).unwrap();
        let vy_tick1 = runtime
            .component_world
            .as_ref()
            .unwrap()
            .physics
            .as_ref()
            .unwrap()
            .borrow()
            .component_velocities("actor-rb")
            .unwrap()
            .0[1];
        assert!(
            (vy_tick1 - 1.0).abs() < 0.05,
            "tick 1 vy ~ 1.0, got {vy_tick1}"
        );

        // Tick 2: force must NOT persist; vy stays constant at ~1.0 instead of rising to ~2.0!
        engine.step(&mut runtime).unwrap();
        let (lin2, ang2) = runtime
            .component_world
            .as_ref()
            .unwrap()
            .physics
            .as_ref()
            .unwrap()
            .borrow()
            .component_velocities("actor-rb")
            .unwrap();
        assert!(
            (lin2[1] - 1.0).abs() < 0.05,
            "tick 2 vy must stay ~1.0, got {}",
            lin2[1]
        );
        assert!(lin2[0] > 5.9, "impulse vx must stay ~6.0, got {}", lin2[0]);
        assert_eq!(ang2, [0.0, 0.0, 0.0]);
        let pos_after_2 = runtime.object_translation("actor").unwrap();

        // Tick 3 fails in Lua: physics must NOT advance and angular velocity must stay [0, 0, 0]!
        assert!(engine.step(&mut runtime).is_err());
        assert_eq!(runtime.tick(), 2);
        assert_eq!(runtime.object_translation("actor").unwrap(), pos_after_2);
        let (_, ang3) = runtime
            .component_world
            .as_ref()
            .unwrap()
            .physics
            .as_ref()
            .unwrap()
            .borrow()
            .component_velocities("actor-rb")
            .unwrap();
        assert_eq!(ang3, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn live_component_patch_updates_rigid_body_and_gravity_without_resetting_tick() {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "cube",
            [0.0, 10.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("cube-rb", RigidBodyType::Dynamic)),
        ));
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();

        for _ in 0..10 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(runtime.tick(), 10);
        let y10 = runtime.object_translation("cube").unwrap()[1];
        assert!(y10 < 10.0);

        // Invert gravity live while keeping tick == 10 and existing velocity!
        let mut updated = scene.clone();
        updated.gravity = Some([0.0, 30.0, 0.0]);
        let patch = LiveComponentPatch::from_scene_diff(&scene, &updated).unwrap();
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        assert_eq!(runtime.tick(), 10);

        for _ in 0..20 {
            engine.step(&mut runtime).unwrap();
        }
        let y30 = runtime.object_translation("cube").unwrap()[1];
        assert!(
            y30 > y10,
            "inverted live gravity should accelerate upward, y10={y10}, y30={y30}"
        );
    }

    #[test]
    #[ignore = "release performance benchmark for 1,000 active rigid bodies <= 4 ms per step budget"]
    fn bench_1k_active_rigid_bodies() {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "floor",
            [0.0, -0.5, 0.0],
            [200.0, 0.5, 200.0],
            Some(rb_component("floor-rb", RigidBodyType::Static)),
        ));
        for i in 0..1_000 {
            let x = (i % 25) as f32 * 2.0 - 24.0;
            let z = ((i / 25) % 40) as f32 * 2.0 - 39.0;
            // Stagger vertical height between y=2.0 and y=6.0 so bodies collide with the floor and stay active across the window.
            let y = 1.5 + (i % 10) as f32 * 0.45;
            scene.objects.push(box_object(
                &format!("body-{i:04}"),
                [x, y, z],
                [0.45, 0.45, 0.45],
                Some(rb_component(
                    &format!("body-{i:04}-rb"),
                    RigidBodyType::Dynamic,
                )),
            ));
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();

        for _ in 0..10 {
            engine.step(&mut runtime).unwrap();
        }
        let mut engine_samples_ms = Vec::with_capacity(120);
        for _ in 0..120 {
            let start = Instant::now();
            engine.step(&mut runtime).unwrap();
            engine_samples_ms.push(start.elapsed().as_secs_f64() * 1_000.0);
        }

        let mut standalone_physics = {
            let runtime2 = engine.reset_component(&scene, 0).unwrap();
            std::rc::Rc::try_unwrap(runtime2.component_world.unwrap().physics.unwrap())
                .expect("standalone physics unwrap")
                .into_inner()
        };
        for _ in 0..10 {
            standalone_physics.step(engine.limits.fixed_dt);
        }
        let mut solver_samples_ms = Vec::with_capacity(120);
        for _ in 0..120 {
            let start = Instant::now();
            standalone_physics.step(engine.limits.fixed_dt);
            solver_samples_ms.push(start.elapsed().as_secs_f64() * 1_000.0);
        }

        engine_samples_ms.sort_by(f64::total_cmp);
        solver_samples_ms.sort_by(f64::total_cmp);
        let engine_p50 = engine_samples_ms[engine_samples_ms.len() / 2];
        let engine_p95 = engine_samples_ms[(engine_samples_ms.len() * 95) / 100];
        let solver_p50 = solver_samples_ms[solver_samples_ms.len() / 2];
        let solver_p95 = solver_samples_ms[(solver_samples_ms.len() * 95) / 100];
        eprintln!(
            "BENCH_1K_RIGID_BODIES solver_p50={solver_p50:.3}ms solver_p95={solver_p95:.3}ms engine_p50={engine_p50:.3}ms engine_p95={engine_p95:.3}ms"
        );
        assert!(
            engine_p50 <= 4.0,
            "1k rigid bodies exceeded 4.0 ms budget: engine_p50={engine_p50:.3} ms"
        );
    }

    #[test]
    fn lua_raycast_and_shapecast_support_filters_sensors_and_collider_only_scenes() {
        let mut scene = base_scene();
        // Collider-only scene (NO rigid bodies): broad phase must be refreshed at reset!
        let mut sensor = box_object("zone", [2.0, 0.0, 0.0], [0.5, 1.0, 1.0], None);
        if let Component::Collider { role, .. } = &mut sensor.components[1].kind {
            *role = ColliderRole::Sensor;
        }
        scene.objects.push(sensor);
        scene
            .objects
            .push(box_object("wall", [5.0, 0.0, 0.0], [0.5, 2.0, 2.0], None));
        scene
            .objects
            .push(box_object("far", [9.0, 0.0, 0.0], [0.5, 2.0, 2.0], None));
        let mut settings = rot_scene::physics_settings::PhysicsSettings::default();
        settings.set_layer_name(31, Some("Far".into())).unwrap();
        settings.set_layer_name(30, Some("17".into())).unwrap();
        settings.set_collision(31, 0, false).unwrap();
        settings.set_collision(31, 31, false).unwrap();
        let far = settings.assignment(31).unwrap();
        scene.objects[0].set_layer_assignment(far);
        scene.objects[2].set_layer_assignment(far);
        let mut caster = box_object("caster", [0.0, 0.0, 0.0], [0.2, 0.2, 0.2], None);
        if let Component::Collider { shape, .. } = &mut caster.components[1].kind {
            *shape = ColliderShape::Sphere { radius: 0.2 };
        }
        scene.script_files.insert(
            "ray-src".into(),
            ScriptFile {
                asset_id: "ray-src".into(),
                path: "Scripts/ray.lua".into(),
                text: r#"return {
    on_start = function(o, props, host)
        assert(host.self.layer == "Default")
        host.self:set_layer("Far")
        assert(host.self.layer == "Far")
    end,
    on_update = function(o, props, dt, host)
        assert(host.self.layer == "Far")
        local wall = host.find("wall")
        local far = host.layer_mask({"Far"})
        assert(far == 2147483648)
        if host.frame() == 2 then
            assert(wall.layer == "Far")
            assert(host.raycast({0, 0, 0}, {1, 0, 0}, 20, {layers = far}).object_id == "wall")
            wall:set_layer("Default")
            assert(wall.layer == "Default")
            error("discard staged layer")
        end
        local r1 = host.raycast({0, 0, 0}, {1, 0, 0}, 20.0)
        assert(r1 ~= nil and r1.object.id == "wall" and r1.object_id == "wall", "default raycast ignores sensor and hits wall")
        assert(math.abs(r1.distance - 4.5) < 0.05, "distance to x=4.5 surface")
        assert(r1.is_sensor == false)
        assert(r1.normal[1] < -0.9)

        local r2 = host.raycast({0, 0, 0}, {1, 0, 0}, 20.0, { include_sensors = true })
        assert(r2 ~= nil and r2.object.id == "zone" and r2.is_sensor == true)

        local r3 = host.raycast({1, 0, 0}, {1, 0, 0}, 20.0, { exclude = "wall" })
        assert(r3 ~= nil and r3.object.id == "far")

        local r4 = host.raycast({0, 0, 0}, {0, 1, 0}, 20.0)
        assert(r4 == nil)

        local s1 = host.shapecast({ type = "sphere", radius = 0.25 }, {0, 0, 0}, {1, 0, 0}, 20.0)
        assert(s1 ~= nil and s1.object.id == "wall")
        assert(math.abs(s1.distance - 4.25) < 0.05)

        local b1 = host.shapecast({ type = "box", half_extents = {0.5, 0.5, 0.5} }, {1, 0, 0}, {1, 0, 0}, 20.0, { exclude = "wall" })
        assert(b1 ~= nil and b1.object.id == "far")

        local c1 = host.shapecast({ type = "capsule", radius = 0.25, height = 1.5 }, {0, 0, 0}, {1, 0, 0}, 20.0)
        assert(c1 ~= nil and c1.object.id == "wall")

        local filtered = host.raycast({0, 0, 0}, {1, 0, 0}, 20, {layers = {"Far"}})
        assert(filtered.object_id == "far")
        local sensor = host.raycast({0, 0, 0}, {1, 0, 0}, 20, {layers = far, include_sensors = true})
        assert(sensor.object_id == "zone" and sensor.is_sensor)
        assert(host.raycast({0, 0, 0}, {1, 0, 0}, 20, {layers = {}}) == nil)
        local spec = {type = "sphere", radius = 0.25}
        local filtered_shape = host.shapecast(spec, {0, 0, 0}, {1, 0, 0}, 20, {layers = far})
        assert(filtered_shape.object_id == "far")
        assert(host.shapecast(spec, {0, 0, 0}, {1, 0, 0}, 20, {layers = 0}) == nil)

        local zone = host.find("zone")
        assert(host.sweep(host.self, {12, 0, 0}, {layers = far}).target_id == "far")
        assert(host.sweep(host.self, {12, 0, 0}, {layers = {}}).outcome == "clear")
        assert(host.overlap(host.self, {2, 0, 0}, zone, {layers = {"Far"}}).overlapping)
        local excluded = host.overlap(host.self, {2, 0, 0}, zone, {layers = {"Default"}})
        assert(not excluded.overlapping and excluded.signed_distance == nil)
        wall:set_layer("Far")
        assert(wall.layer == "Far")
    end,
}"#
                .into(),
            },
        );
        caster.components.push(ComponentInstance {
            id: "caster-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("caster".into()),
                    source_id: "ray-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
        scene.objects.push(caster);

        let mut engine = Engine::new(Limits::default()).unwrap();
        let session = crate::SceneSession::new(vec![], scene.id.clone())
            .with_physics_settings(settings.clone());
        let mut runtime = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 1);
        let world = runtime.component_world.as_ref().unwrap();
        assert_eq!(world.layer_overrides.as_ref().unwrap()["wall"], far);
        assert_eq!(world.scene.objects[1].layer, 0);
        let failed = engine.step(&mut runtime).unwrap_err();
        assert!(
            failed.message.contains("discard staged layer"),
            "{failed:?}"
        );
        assert_eq!(runtime.tick(), 1);
        let world = runtime.component_world.as_ref().unwrap();
        assert_eq!(world.layer_overrides.as_ref().unwrap()["wall"], far);

        for (call, expected) in [
            (r#"host.layer_mask({"missing"})"#, "unknown collision layer"),
            ("host.layer_mask({17})", "layer names must be strings"),
            (
                r#"host.layer_mask({[1] = "Far", [3] = "Far"})"#,
                "layer names must be a sequence",
            ),
            ("host.self:set_layer(17)", "set_layer requires a layer name"),
        ] {
            scene.script_files.get_mut("ray-src").unwrap().text =
                format!("return {{on_start = function(_, _, host) {call} end}}");
            let session = crate::SceneSession::new(vec![], scene.id.clone())
                .with_physics_settings(settings.clone());
            let error = engine
                .reset_component_with_session(&scene, 0, false, session)
                .unwrap_err();
            assert!(error.message.contains(expected), "{error:?}");
        }
    }

    #[test]
    fn physics_collision_and_trigger_events_dispatch_and_roll_back_on_error() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, 0.0, 0.0]);
        scene.objects.push(box_object(
            "floor",
            [0.0, 0.0, 0.0],
            [4.0, 0.5, 4.0],
            Some(rb_component("floor-rb", RigidBodyType::Static)),
        ));
        let mut zone = box_object("zone", [5.0, 0.0, 0.0], [0.5, 0.5, 0.5], None);
        if let Component::Collider { role, .. } = &mut zone.components[1].kind {
            *role = ColliderRole::Sensor;
        }
        scene.objects.push(zone);
        // Box overlapping floor slightly after downward move, then teleported away.
        scene.objects.push(box_object(
            "mover",
            [0.0, 1.05, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("mover-rb", RigidBodyType::Dynamic)),
        ));
        scene.script_files.insert(
            "ev-src".into(),
            ScriptFile {
                asset_id: "ev-src".into(),
                path: "Scripts/events.lua".into(),
                text: r#"local ticks = 0
local entered_zone = false
return {
    on_collision_enter = function(o, props, other, host)
        host.log("col_enter:" .. other.id)
    end,
    on_collision_exit = function(o, props, other, host)
        host.log("col_exit:" .. other.id)
    end,
    on_trigger_enter = function(o, props, other, host)
        host.log("trig_enter:" .. other.id)
        if other.id == "zone" then
            if entered_zone then error("intentional trigger failure") end
            entered_zone = true
        end
    end,
    on_trigger_exit = function(o, props, other, host)
        host.log("trig_exit:" .. other.id)
    end,
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local rb = host.self:component("RigidBody")
        if ticks == 1 then
            rb:set_velocity({0, -6.0, 0})
        elseif ticks == 5 then
            rb:set_velocity({0, 0, 0})
            o.translation = {5.0, 0.0, 0.0}
        elseif ticks == 8 then
            o.translation = {5.0, 5.0, 0.0}
        elseif ticks == 11 then
            o.translation = {5.0, 0.0, 0.0}
        end
    end,
}"#
                .into(),
            },
        );
        scene.objects[2].components.push(ComponentInstance {
            id: "mover-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("mover".into()),
                    source_id: "ev-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut seen_logs = Vec::new();
        let mut failed = false;
        for _ in 0..15 {
            let before = runtime.tick();
            if let Err(error) = engine.step(&mut runtime) {
                assert!(
                    error.message.contains("intentional trigger failure"),
                    "{error:?}"
                );
                assert_eq!(
                    runtime.tick(),
                    before,
                    "failed contact callback must roll back"
                );
                failed = true;
                break;
            }
            for log in &runtime.script_logs {
                seen_logs.push(log.message.clone());
            }
        }
        assert!(
            seen_logs.iter().any(|m| m == "col_enter:floor"),
            "{seen_logs:?}"
        );
        assert!(
            seen_logs.iter().any(|m| m == "col_exit:floor"),
            "{seen_logs:?}"
        );
        assert!(
            seen_logs.iter().any(|m| m == "trig_enter:zone"),
            "{seen_logs:?}"
        );
        assert!(
            seen_logs.iter().any(|m| m == "trig_exit:zone"),
            "{seen_logs:?}"
        );

        assert!(failed, "reentering the zone must run its failing callback");
        assert!(
            !runtime
                .component_world
                .as_ref()
                .unwrap()
                .physics
                .as_ref()
                .unwrap()
                .borrow()
                .pending_events()
                .is_empty(),
            "pending contact events must be preserved when tick rolls back"
        );
    }

    #[test]
    fn joints_fixed_hinge_slider_ball_and_spring_constrain_dynamic_bodies() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, -20.0, 0.0]);
        // Fixed joint at y=5 holding a dynamic box against gravity.
        let mut fixed_box = box_object(
            "fixed_box",
            [0.0, 5.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("fixed-rb", RigidBodyType::Dynamic)),
        );
        fixed_box.components.push(ComponentInstance {
            id: "fixed-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Fixed,
                connected_body: None,
                anchor: [0.0; 3],
                connected_anchor: [0.0, 5.0, 0.0],
                axis: [0.0, 1.0, 0.0],
                limits: None,
                rest_length: 1.0,
                stiffness: 100.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        scene.objects.push(fixed_box);

        // Hinge joint around Z with anchor at [5, 5, 0], arm offset +2 along X.
        let mut hinge_box = box_object(
            "hinge_box",
            [7.0, 5.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("hinge-rb", RigidBodyType::Dynamic)),
        );
        hinge_box.components.push(ComponentInstance {
            id: "hinge-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Hinge,
                connected_body: None,
                anchor: [-2.0, 0.0, 0.0],
                connected_anchor: [5.0, 5.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                limits: None,
                rest_length: 1.0,
                stiffness: 100.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        scene.objects.push(hinge_box);

        // Slider joint along X axis holding box vertically at y=5 despite gravity!
        let mut slider_box = box_object(
            "slider_box",
            [12.0, 5.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("slider-rb", RigidBodyType::Dynamic)),
        );
        slider_box.components.push(ComponentInstance {
            id: "slider-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Slider,
                connected_body: None,
                anchor: [0.0; 3],
                connected_anchor: [12.0, 5.0, 0.0],
                axis: [1.0, 0.0, 0.0],
                limits: Some([-3.0, 3.0]),
                rest_length: 1.0,
                stiffness: 100.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        scene.objects.push(slider_box);

        // Ball joint around world anchor [20, 5, 0], arm offset +2 along X.
        let mut ball_box = box_object(
            "ball_box",
            [22.0, 5.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("ball-rb", RigidBodyType::Dynamic)),
        );
        ball_box.components.push(ComponentInstance {
            id: "ball-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Ball,
                connected_body: None,
                anchor: [-2.0, 0.0, 0.0],
                connected_anchor: [20.0, 5.0, 0.0],
                axis: [0.0, 1.0, 0.0],
                limits: None,
                rest_length: 1.0,
                stiffness: 100.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        scene.objects.push(ball_box);

        // Spring joint between static ceiling at [30, 8, 0] and dynamic box at [30, 4, 0].
        scene.objects.push(box_object(
            "spring_top",
            [30.0, 8.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("spring-top-rb", RigidBodyType::Static)),
        ));
        let mut spring_box = box_object(
            "spring_box",
            [30.0, 4.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("spring-rb", RigidBodyType::Dynamic)),
        );
        spring_box.components.push(ComponentInstance {
            id: "spring-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Spring,
                connected_body: Some("spring_top".into()),
                anchor: [0.0; 3],
                connected_anchor: [0.0; 3],
                axis: [0.0, 1.0, 0.0],
                limits: None,
                rest_length: 2.0,
                stiffness: 200.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        scene.objects.push(spring_box);

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..30 {
            engine.step(&mut runtime).unwrap();
        }
        let fixed_y = runtime.object_translation("fixed_box").unwrap()[1];
        assert!((fixed_y - 5.0).abs() < 0.05, "fixed y={fixed_y}");
        let hinge_p = runtime.object_translation("hinge_box").unwrap();
        let hinge_dist = ((hinge_p[0] - 5.0).powi(2) + (hinge_p[1] - 5.0).powi(2)).sqrt();
        assert!(
            (hinge_dist - 2.0).abs() < 0.1,
            "hinge pendulum radius={hinge_dist}"
        );
        assert!(hinge_p[1] < 5.0, "hinge swung downward under gravity");
        let slider_y = runtime.object_translation("slider_box").unwrap()[1];
        assert!((slider_y - 5.0).abs() < 0.05, "slider y={slider_y}");
        let ball_p = runtime.object_translation("ball_box").unwrap();
        let ball_dist =
            ((ball_p[0] - 20.0).powi(2) + (ball_p[1] - 5.0).powi(2) + ball_p[2].powi(2)).sqrt();
        assert!(
            (ball_dist - 2.0).abs() < 0.1,
            "ball pendulum radius={ball_dist}"
        );
        let spring_y = runtime.object_translation("spring_box").unwrap()[1];
        assert!(
            spring_y > 4.2,
            "spring pulls stretched box up toward y=6, got {spring_y}"
        );
    }

    #[test]
    fn physics_debug_samples_resting_contacts_sensors_and_rotated_hinge_after_commit() {
        let mut scene = base_scene();
        let mut settings = rot_scene::physics_settings::PhysicsSettings::default();
        settings.set_layer_name(1, Some("Ground".into())).unwrap();
        let mut platform = box_object("parent", [0.0, -0.5, 0.0], [0.5; 3], None);
        platform.transform.rotation = [0.0, std::f32::consts::FRAC_PI_2, 0.0];
        platform.components.clear();
        let mut floor = box_object("floor", [0.0; 3], [4.0, 0.5, 1.0], None);
        floor.parent = Some(platform.id.clone());
        floor.set_layer_assignment(settings.assignment(1).unwrap());
        let mut sensor = box_object("sensor", [0.0, 0.5, 0.0], [0.6; 3], None);
        if let Component::Collider { role, .. } = &mut sensor.components[1].kind {
            *role = ColliderRole::Sensor;
        }
        let cube = box_object(
            "cube",
            [0.0, 0.8, 0.0],
            [0.3; 3],
            Some(rb_component("cube-body", RigidBodyType::Dynamic)),
        );
        let mut hinge = box_object(
            "hinge",
            [10.0, 4.0, 0.0],
            [0.2; 3],
            Some(rb_component("hinge-body", RigidBodyType::Dynamic)),
        );
        hinge.transform.rotation = [0.0, 0.0, std::f32::consts::FRAC_PI_2];
        hinge.components.push(ComponentInstance {
            id: "hinge-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Hinge,
                connected_body: None,
                anchor: [0.5, 0.0, 0.0],
                connected_anchor: [10.0, 4.5, 0.0],
                axis: [1.0, 0.0, 0.0],
                limits: None,
                rest_length: 1.0,
                stiffness: 100.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        let mut disabled = hinge.components.last().unwrap().clone();
        disabled.id = "disabled-joint".into();
        disabled.enabled = false;
        hinge.components.push(disabled);
        scene.objects.extend([platform, floor, sensor, cube, hinge]);

        let mut engine = Engine::new(Limits::default()).unwrap();
        let session = crate::SceneSession::new(vec![], scene.id.clone())
            .with_physics_settings(settings.clone());
        let mut runtime = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        engine.step(&mut runtime).unwrap();
        assert!(runtime.physics_debug().is_none());
        runtime.configure_physics_debug(7);
        for _ in 0..150 {
            engine.step(&mut runtime).unwrap();
        }
        let sample = runtime.physics_debug().unwrap().clone();
        assert_eq!(
            (sample.epoch, sample.tick, sample.commit_revision),
            (7, 151, 151)
        );
        let contact = sample
            .contacts
            .iter()
            .find(|contact| contact.shapes[0].object == "cube")
            .unwrap();
        assert_eq!(
            (
                contact.shapes[1].component.as_str(),
                contact.shapes[1].layer
            ),
            ("floor-col", 1)
        );
        assert!(
            contact.normal[1] > 0.99 && contact.point[1].abs() < 0.01,
            "{contact:?}"
        );
        assert_eq!(sample.sensors.len(), 1);
        let sensor = &sample.sensors[0];
        assert!(sensor
            .shapes
            .iter()
            .any(|shape| shape.component == "sensor-col" && shape.is_sensor));
        assert_eq!(sensor.center, [0.0, 0.5, 0.0]);
        assert_eq!(sample.joints.len(), 1);
        let joint = &sample.joints[0];
        assert_eq!(joint.component, "hinge-joint");
        assert_eq!(joint.connected, None);
        assert_eq!(joint.anchors[1], [10.0, 4.5, 0.0]);
        assert!((joint.anchors[0][1] - 4.5).abs() < 0.02, "{joint:?}");
        assert!(joint.axis.unwrap()[0] > 0.99, "{joint:?}");

        settings.set_collision(0, 1, false).unwrap();
        assert!(runtime.set_physics_settings(settings));
        assert!(runtime.physics_debug().is_none());
        engine.step(&mut runtime).unwrap();
        let next = runtime.physics_debug().unwrap();
        assert_eq!(next.tick, 152);
        assert!(next.contacts.is_empty(), "{:?}", next.contacts);
        assert_eq!(next.sensors.len(), 1);
        assert!(
            !sample.contacts.is_empty(),
            "retained snapshot is immutable"
        );
        let clock = runtime.scene_flow.snapshot(0.0, 1.0 / 60.0);
        clock.set_scale(0.0).unwrap();
        runtime.scene_flow.commit(clock.take());
        engine.step(&mut runtime).unwrap();
        assert_eq!(runtime.tick(), 153);
        assert!(
            runtime.physics_debug().is_none(),
            "a zero-time step must not relabel contacts"
        );
        runtime.configure_physics_debug(0);
        assert!(runtime.physics_debug().is_none());
    }

    #[test]
    fn physics_debug_caps_each_sensor_record_without_affecting_the_step() {
        let mut scene = base_scene();
        let cube = box_object(
            "cube",
            [0.0; 3],
            [0.25; 3],
            Some(rb_component("cube-body", RigidBodyType::Dynamic)),
        );
        scene.objects.push(cube);
        for index in 0..130 {
            let mut sensor = box_object(&format!("sensor-{index}"), [0.0; 3], [0.5; 3], None);
            if let Component::Collider { role, .. } = &mut sensor.components[1].kind {
                *role = ColliderRole::Sensor;
            }
            scene.objects.push(sensor);
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        runtime.configure_physics_debug(1);
        engine.step(&mut runtime).unwrap();
        let sample = runtime.physics_debug().unwrap();
        assert_eq!(sample.tick, 1);
        assert!(sample.contacts.is_empty());
        assert_eq!(sample.sensors.len(), 128);
        assert!(sample.truncated);
    }

    #[test]
    fn physics_debug_character_controller_grounding_walls_steps_slopes_and_triggers() {
        let mut scene = base_scene();
        scene.objects.push(box_object(
            "floor",
            [0.0, -0.5, 0.0],
            [30.0, 0.5, 30.0],
            None,
        ));
        // Step height 0.25 at x=2.0..=4.0 (top y=0.25) -> climbable with step_height=0.35.
        scene.objects.push(box_object(
            "step",
            [3.0, 0.125, 0.0],
            [1.0, 0.125, 2.0],
            None,
        ));
        // Tall blocker wall at x=6.0..=7.0 (top y=2.0) -> blocks movement.
        scene
            .objects
            .push(box_object("wall", [6.5, 1.0, 0.0], [0.5, 1.0, 2.0], None));
        // Steep rotated ramp at z=5 (tilted 60 deg around X -> normal slope steeper than 45 deg).
        let mut steep = box_object("steep_ramp", [0.0, 1.0, 5.0], [2.0, 0.2, 2.5], None);
        steep.transform.rotation = [1.05, 0.0, 0.0]; // ~60 degrees
        scene.objects.push(steep);
        // Trigger sensor along X path at x=1.5.
        let mut trig = box_object("trigger_pad", [1.5, 0.8, 0.0], [0.3, 0.8, 1.0], None);
        if let Component::Collider { role, .. } = &mut trig.components[1].kind {
            *role = ColliderRole::Sensor;
        }
        scene.objects.push(trig);

        let mut player = box_object("player", [0.0, 0.05, 0.0], [0.2, 0.2, 0.2], None);
        player
            .components
            .retain(|c| !matches!(c.kind, Component::Collider { .. }));
        player.components.push(ComponentInstance {
            id: "player-cc".into(),
            enabled: true,
            kind: Component::CharacterController {
                radius: 0.4,
                height: 1.8,
                offset: [0.0, 0.9, 0.0],
                slope_limit_degrees: 45.0,
                step_height: 0.35,
                skin_width: 0.02,
                snap_to_ground: 0.2,
            },
        });
        scene.script_files.insert(
            "cc-src".into(),
            ScriptFile {
                asset_id: "cc-src".into(),
                path: "Scripts/cc.lua".into(),
                text: r#"local ticks = 0
return {
    on_trigger_enter = function(o, props, other, host)
        host.log("cc_trigger:" .. other.id)
    end,
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        local cc = host.self:component("CharacterController")
        if ticks <= 3 then
            local m = cc:move({0, -0.05, 0})
            if ticks >= 2 then
                assert(m.grounded == true, "grounded on flat floor")
                assert(cc.grounded == true)
            end
        elseif ticks <= 35 then
            -- Walk +X over trigger, step up 0.25, then stop against tall wall at x=6.0.
            cc:move({0.2, -0.05, 0})
        elseif ticks == 36 then
            o.translation = {0.0, 0.05, 2.9}
        elseif ticks <= 50 then
            -- Walk +Z into 60-degree steep ramp: slope must block/slide rather than climbing freely.
            cc:move({0, -0.05, 0.15})
        end
    end,
}"#
                .into(),
            },
        );
        player.components.push(ComponentInstance {
            id: "player-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("player".into()),
                    source_id: "cc-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
        scene.objects.push(player);

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        runtime.configure_physics_debug(1);
        let mut saw_ground_sweep = false;
        let mut saw_sensor_snapshot = false;
        let mut saw_trigger = false;
        let mut max_step_y = 0.0_f32;
        let mut max_x_at_wall = 0.0_f32;
        for t in 0..50 {
            engine.step(&mut runtime).unwrap();
            let snapshot = runtime.physics_debug().unwrap();
            saw_ground_sweep |= snapshot.sweeps.iter().any(|sweep| {
                sweep.shapes[0].component == "player-cc"
                    && sweep.shapes[1].component == "floor-col"
                    && sweep.normal[1] > 0.99
                    && sweep.point[1].abs() < 0.03
            });
            saw_sensor_snapshot |= snapshot.sensors.iter().any(|sensor| {
                sensor
                    .shapes
                    .iter()
                    .any(|shape| shape.component == "trigger_pad-col")
            });
            if runtime
                .script_logs
                .iter()
                .any(|l| l.message == "cc_trigger:trigger_pad")
            {
                saw_trigger = true;
            }
            if t < 35 {
                let p = runtime.object_translation("player").unwrap();
                max_step_y = max_step_y.max(p[1]);
                max_x_at_wall = max_x_at_wall.max(p[0]);
            }
        }
        assert!(saw_ground_sweep);
        assert!(saw_sensor_snapshot);
        assert!(
            saw_trigger,
            "CC moving through sensor must trigger on_trigger_enter"
        );
        assert!(
            max_step_y >= 0.2,
            "CC must climb step of 0.25, max_y={max_step_y}"
        );
        assert!(
            max_x_at_wall < 5.7,
            "CC must be blocked by wall at x=6.0, max_x={max_x_at_wall}"
        );
        let after_steep = runtime.object_translation("player").unwrap();
        assert!(
            after_steep[1] < 0.8,
            "CC must not climb 60 deg steep ramp, y={}",
            after_steep[1]
        );

        let mut settings = rot_scene::physics_settings::PhysicsSettings::default();
        settings.set_layer_name(31, Some("Wall".into())).unwrap();
        settings.set_collision(0, 31, false).unwrap();
        scene
            .objects
            .iter_mut()
            .find(|object| object.id == "wall")
            .unwrap()
            .set_layer_assignment(settings.assignment(31).unwrap());
        let session =
            crate::SceneSession::new(vec![], scene.id.clone()).with_physics_settings(settings);
        let mut unblocked = engine
            .reset_component_with_session(&scene, 0, false, session)
            .unwrap();
        for _ in 0..35 {
            engine.step(&mut unblocked).unwrap();
        }
        assert!(unblocked.object_translation("player").unwrap()[0] > 6.0);
    }

    #[test]
    fn live_component_patch_updates_joint_and_character_controller_without_resetting_tick() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, -20.0, 0.0]);
        let mut box1 = box_object(
            "pendulum",
            [1.0, 5.0, 0.0],
            [0.5, 0.5, 0.5],
            Some(rb_component("p-rb", RigidBodyType::Dynamic)),
        );
        box1.components.push(ComponentInstance {
            id: "p-joint".into(),
            enabled: true,
            kind: Component::Joint {
                kind: JointKind::Fixed,
                connected_body: None,
                anchor: [0.0; 3],
                connected_anchor: [1.0, 5.0, 0.0],
                axis: [0.0, 0.0, 1.0],
                limits: None,
                rest_length: 1.0,
                stiffness: 100.0,
                damping: 5.0,
                collide_connected: false,
                motor: None,
                break_force: None,
                break_torque: None,
            },
        });
        scene.objects.push(box1);
        let mut player = box_object("player", [0.0, 0.0, 0.0], [0.2, 0.2, 0.2], None);
        player
            .components
            .retain(|c| !matches!(c.kind, Component::Collider { .. }));
        player.components.push(ComponentInstance {
            id: "p-cc".into(),
            enabled: true,
            kind: Component::CharacterController {
                radius: 0.4,
                height: 1.8,
                offset: [0.0, 0.9, 0.0],
                slope_limit_degrees: 45.0,
                step_height: 0.3,
                skin_width: 0.02,
                snap_to_ground: 0.1,
            },
        });
        scene.objects.push(player);

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        for _ in 0..5 {
            engine.step(&mut runtime).unwrap();
        }
        assert_eq!(runtime.tick(), 5);

        let mut updated = scene.clone();
        updated.objects[0].components[3].kind = Component::Joint {
            kind: JointKind::Hinge,
            connected_body: None,
            anchor: [-1.0, 0.0, 0.0],
            connected_anchor: [0.0, 5.0, 0.0],
            axis: [0.0, 0.0, 1.0],
            limits: None,
            rest_length: 1.0,
            stiffness: 100.0,
            damping: 5.0,
            collide_connected: false,
            motor: None,
            break_force: None,
            break_torque: None,
        };
        updated.objects[1].components[1].kind = Component::CharacterController {
            radius: 0.4,
            height: 1.8,
            offset: [0.0, 0.9, 0.0],
            slope_limit_degrees: 60.0,
            step_height: 0.5,
            skin_width: 0.02,
            snap_to_ground: 0.1,
        };
        let patch = LiveComponentPatch::from_scene_diff(&scene, &updated).unwrap();
        assert!(engine.apply_live_patch(&mut runtime, &patch).unwrap());
        assert_eq!(runtime.tick(), 5);
        for _ in 0..10 {
            engine.step(&mut runtime).unwrap();
        }
        assert!(runtime.object_translation("pendulum").unwrap()[1] < 4.95);
    }

    #[test]
    fn moving_standalone_owner_with_two_offset_colliders_preserves_both_offsets() {
        let mut scene = base_scene();
        scene.gravity = Some([0.0, -20.0, 0.0]);
        scene.script_files.insert(
            "move-pair-src".into(),
            ScriptFile {
                asset_id: "move-pair-src".into(),
                path: "Scripts/move_pair.lua".into(),
                text: r#"local ticks = 0
return {
    on_update = function(o, props, dt, host)
        ticks = ticks + 1
        if ticks == 1 then
            o.translation = {10.0, 0.0, 0.0}
        elseif ticks == 2 then
            local left = host.raycast({8.0, -2.0, 0.0}, {0.0, 1.0, 0.0}, 3.0, {exclude_self = false})
            local right = host.raycast({13.0, -2.0, 0.0}, {0.0, 1.0, 0.0}, 3.0, {exclude_self = false})
            local gap = host.raycast({10.0, -2.0, 0.0}, {0.0, 1.0, 0.0}, 3.0, {exclude_self = false})
            host.log("left:" .. (left and left.object_id or "none"))
            host.log("right:" .. (right and right.object_id or "none"))
            host.log("gap:" .. (gap and gap.object_id or "none"))
        end
    end,
}"#
                .into(),
            },
        );
        let mut pair = box_object("pair", [0.0, 0.0, 0.0], [0.5, 0.5, 0.5], None);
        pair.components
            .retain(|c| !matches!(c.kind, Component::Collider { .. }));
        pair.components.push(ComponentInstance {
            id: "pair-left".into(),
            enabled: true,
            kind: Component::Collider {
                role: ColliderRole::Blocker,
                offset: [-2.0, 0.0, 0.0],
                shape: ColliderShape::Box {
                    half_extents: [0.5, 0.5, 0.5],
                },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        });
        pair.components.push(ComponentInstance {
            id: "pair-right".into(),
            enabled: true,
            kind: Component::Collider {
                role: ColliderRole::Blocker,
                offset: [3.0, 0.0, 0.0],
                shape: ColliderShape::Box {
                    half_extents: [0.5, 0.5, 0.5],
                },
                friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                bounciness: 0.0,
                one_way: None,
                material: None,
            },
        });
        pair.components.push(ComponentInstance {
            id: "pair-script".into(),
            enabled: true,
            kind: Component::Script {
                binding: BehaviorBinding {
                    target: BindingTarget::Object("pair".into()),
                    source_id: "move-pair-src".into(),
                    enabled: true,
                    properties: BTreeMap::new(),
                    state_defaults: BTreeMap::new(),
                    commands: BTreeMap::new(),
                },
                source_kind: None,
                movement: ScriptMovement::Ordinary,
            },
        });
        scene.objects.push(pair);
        // Drop a dynamic box above each moved offset (x = 8 and x = 13).
        scene.objects.push(box_object(
            "left_probe",
            [8.0, 2.0, 0.0],
            [0.3, 0.3, 0.3],
            Some(rb_component("left-rb", RigidBodyType::Dynamic)),
        ));
        scene.objects.push(box_object(
            "right_probe",
            [13.0, 2.0, 0.0],
            [0.3, 0.3, 0.3],
            Some(rb_component("right-rb", RigidBodyType::Dynamic)),
        ));

        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut logs = Vec::new();
        for _ in 0..40 {
            engine.step(&mut runtime).unwrap();
            for log in &runtime.script_logs {
                logs.push(log.message.clone());
            }
        }
        assert!(logs.iter().any(|m| m == "left:pair"), "logs={logs:?}");
        assert!(logs.iter().any(|m| m == "right:pair"), "logs={logs:?}");
        assert!(logs.iter().any(|m| m == "gap:none"), "logs={logs:?}");
        let left_y = runtime.object_translation("left_probe").unwrap()[1];
        let right_y = runtime.object_translation("right_probe").unwrap()[1];
        assert!(
            left_y > 0.7 && left_y < 1.1,
            "left probe should rest on left collider at y~0.8, got {left_y}"
        );
        assert!(
            right_y > 0.7 && right_y < 1.1,
            "right probe should rest on right collider at y~0.8, got {right_y}"
        );
    }
}
