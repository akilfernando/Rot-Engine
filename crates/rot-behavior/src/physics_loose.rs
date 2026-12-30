//! Loose bones: Kinematic bodies on an Animator's bones that physics moves
//! for a while, held to the rest of the character by their own Joint and
//! pulled towards the clip by a second joint with only motors. See
//! `loose_bones.rs` for what decides which bones are loose.
//!
//! A bone lets go in place. Its body keeps its pose and the speed the clip
//! gave it, and its Joint starts from the pose the bone is in: the point it
//! hangs from follows the clip, and limits open as far as the pose reaches
//! past them and close behind the bone as it comes back. So nothing jumps
//! when the clip has a bone where the Joint would not.
//!
//! The scene's Rigid Body and Joint are never changed; only Rapier's are.
use std::collections::{HashMap, HashSet};

use glam::{DMat4, DQuat, DVec3};
use rapier3d_f64::dynamics::{
    GenericJoint, ImpulseJointHandle, JointAxesMask, JointAxis, MotorModel, RigidBodyHandle,
    RigidBodyType as SimulatedType,
};
use rapier3d_f64::geometry::{ColliderHandle, SolverFlags};
use rapier3d_f64::math::{Pose, Rotation, Vector};
use rapier3d_f64::pipeline::{
    ActiveHooks, ContactModificationContext, EventHandler, PairFilterContext, PhysicsHooks,
};
use rot_scene::component_scene::ObjectHierarchy;
use rot_scene::{RigidBodyType, Transform};

use super::super::two_bone_ik::rotation_of;
use super::net::vector;
use super::{pose_from_world, BodyVelocity, PhysicsBodySlot, PhysicsState, PhysicsWorld};

/// A body holding loose bones that goes further off its way or turns more in
/// one tick than this was placed, not moved, and takes them along.
const PLACED_DISTANCE: f64 = 1.0;
const PLACED_TURN: f64 = std::f64::consts::FRAC_PI_6;

const ANGLES: [JointAxis; 3] = [JointAxis::AngX, JointAxis::AngY, JointAxis::AngZ];

/// The object of a character's Animator, and the nearest one from there up
/// that has a body, with whether that is surely the character's own.
pub(crate) type Character = (usize, Option<(usize, bool)>);

/// One loose bone, as the runtime wants it this tick.
pub(crate) struct LoosePose<'a> {
    pub(crate) owner: usize,
    /// Where the clip has the bone, against its parent.
    pub(crate) clip: &'a Transform,
    /// How hard the bone is pulled to the clip, in swings per second, or 0.
    pub(crate) pull: f64,
    pub(crate) character: Character,
    /// Put where its object is this tick, at this velocity and spin.
    pub(crate) placed: Option<BodyVelocity>,
}

/// The population the loose bones belong to, as committed this tick.
pub(crate) struct LooseFrames<'a> {
    pub(crate) hierarchy: &'a ObjectHierarchy,
    pub(crate) local: &'a [Transform],
    pub(crate) matrices: &'a [DMat4],
    pub(crate) rotations: &'a [DQuat],
}

/// A loose bone's own Joint while it is loose.
#[derive(Clone, Debug)]
struct Hold {
    /// The Joint's component, to find it again after a rebuild.
    component_id: String,
    handle: ImpulseJointHandle,
    /// The body it hangs from.
    connected: usize,
    /// The Joint as the scene builds it.
    authored: GenericJoint,
    /// How the connected body's frame is turned so the pose fits the axes a
    /// Hinge or Fixed joint holds.
    bend: DQuat,
    /// How far each turn's limits are open below and above.
    open: [[f64; 2]; 3],
    /// The clip's turn against the connected body a tick ago.
    clip: Option<DQuat>,
    /// How fast that turned in the last tick.
    turning: Option<DVec3>,
    pull: Option<ImpulseJointHandle>,
    /// What the pull has to turn, about each of the bone's own axes
    /// ([`PhysicsState::loads`]).
    load: DVec3,
}

#[derive(Clone, Debug)]
struct LooseBody {
    slot: usize,
    /// The object everything of the character is at or below. The bone
    /// passes through what else is there.
    family: usize,
    /// Whether the body above the character's Animator is its own.
    own: bool,
    hold: Option<Hold>,
}

/// How a Kinematic body that holds loose bones goes.
#[derive(Clone, Copy, Debug)]
struct Stride {
    slot: usize,
    /// The velocity physics has it move at.
    speed: DVec3,
    /// The velocity it was asked to go at in the last tick.
    asked: DVec3,
    /// It was placed in the last tick.
    placed: bool,
}

/// What a tick does to the loose bones of a body that was placed, or that
/// goes on as it was placed.
#[derive(Clone, Copy, Debug)]
struct Taken {
    by: Option<Pose>,
    /// Its velocity before.
    speed: DVec3,
    faster: DVec3,
}

/// The colliders of loose bones and of the characters they belong to.
#[derive(Clone, Debug, Default)]
struct Families {
    /// A loose bone's colliders, with its family's place in `members`.
    loose: HashMap<ColliderHandle, usize>,
    members: Vec<(usize, HashSet<ColliderHandle>)>,
}

impl Families {
    /// Whether one of the two is a loose bone's and the other its own
    /// character's.
    fn pass(&self, a: ColliderHandle, b: ColliderHandle) -> bool {
        let own = |loose: ColliderHandle, other: ColliderHandle| {
            self.loose
                .get(&loose)
                .is_some_and(|&family| self.members[family].1.contains(&other))
        };
        own(a, b) || own(b, a)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Loose {
    /// In the order of the body slots: parents before children.
    bodies: Vec<LooseBody>,
    /// The Kinematic bodies they hang from.
    strides: Vec<Stride>,
    families: Families,
}

impl Loose {
    pub(super) fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// Step the world, with the contact hook loose bones need over `rest`
    /// while there are any.
    pub(super) fn step(
        &self,
        world: &mut PhysicsWorld,
        rest: &dyn PhysicsHooks,
        events: &dyn EventHandler,
    ) {
        if self.is_empty() {
            world.step_with_events(rest, events);
        } else {
            let hooks = Hooks {
                families: &self.families,
                rest,
            };
            world.step_with_events(&hooks, events);
        }
    }
}

/// The contact hooks of a world with loose bones, over the ones it has
/// without them.
struct Hooks<'a> {
    families: &'a Families,
    rest: &'a dyn PhysicsHooks,
}

impl PhysicsHooks for Hooks<'_> {
    fn filter_contact_pair(&self, context: &PairFilterContext) -> Option<SolverFlags> {
        if self.families.pass(context.collider1, context.collider2) {
            return None;
        }
        self.rest.filter_contact_pair(context)
    }

    fn filter_intersection_pair(&self, context: &PairFilterContext) -> bool {
        self.rest.filter_intersection_pair(context)
    }

    fn modify_solver_contacts(&self, context: &mut ContactModificationContext) {
        self.rest.modify_solver_contacts(context);
    }
}

impl PhysicsBodySlot {
    /// Whether physics decides where the body is: a Dynamic body no other
    /// game controls, or a loose bone.
    pub(super) fn simulated(&self) -> bool {
        (self.body_type == RigidBodyType::Dynamic && !self.driven) || self.loose
    }
}

fn quat(rotation: &Rotation) -> DQuat {
    DQuat::from_array(rotation.to_array()).normalize()
}

fn rotation(quat: DQuat) -> Rotation {
    Rotation::from_array(quat.normalize().to_array())
}

/// The same turn the short way round.
fn short(turn: DQuat) -> DQuat {
    if turn.w < 0.0 {
        -turn
    } else {
        turn
    }
}

/// How the joint's frames lie against each other when the owner is turned by
/// `turn` against the connected body, as Rapier measures it.
fn frames_apart(joint: &GenericJoint, turn: DQuat) -> DQuat {
    let own = quat(&joint.local_frame1.rotation);
    let other = quat(&joint.local_frame2.rotation);
    short((own.inverse() * turn.inverse() * other).normalize())
}

/// The part of `apart` the joint's held axes do not allow, to be taken out of
/// the connected body's frame.
fn bend_of(joint: &GenericJoint, apart: DQuat) -> DQuat {
    let held = |axis: JointAxesMask| joint.locked_axes.contains(axis);
    if held(JointAxesMask::ANG_AXES) {
        return apart.inverse();
    }
    if held(JointAxesMask::ANG_Y | JointAxesMask::ANG_Z) {
        // What turns about X stays: a Hinge measures it.
        let about = DQuat::from_xyzw(apart.x, 0.0, 0.0, apart.w);
        if about.length_squared() < 1e-12 {
            return DQuat::IDENTITY;
        }
        return (apart.inverse() * about.normalize()).normalize();
    }
    DQuat::IDENTITY
}

/// How far a turn is past each end of `limits`, measured as Rapier does.
fn past(limits: [f64; 2], component: f64, w: f64) -> [f64; 2] {
    let middle = (limits[0] + limits[1]) * 0.5;
    let half = (limits[1] - limits[0]) * 0.5;
    let mut angle = 2.0 * component.atan2(w) - middle;
    angle -= (angle / std::f64::consts::TAU).round() * std::f64::consts::TAU;
    [(-half - angle).max(0.0), (angle - half).max(0.0)]
}

impl Hold {
    /// Point the Joint and the pull at where the clip has the bone: turned by
    /// `clip` against the connected body, hanging from `at` in its frame.
    /// `now` is how it is turned.
    fn aim(&mut self, joint: &mut GenericJoint, clip: DQuat, at: DVec3, now: DQuat, follow: f64) {
        let wanted = bend_of(&self.authored, frames_apart(&self.authored, clip));
        self.bend = self.bend.slerp(wanted, follow).normalize();
        let mut bent = self.authored;
        bent.local_frame2.rotation =
            rotation(quat(&self.authored.local_frame2.rotation) * self.bend);
        joint.local_frame2 = Pose::from_parts(
            Vector::from_array(at.to_array()),
            bent.local_frame2.rotation,
        );
        let (clip, now) = (frames_apart(&bent, clip), frames_apart(&bent, now));
        for (row, axis) in ANGLES.into_iter().enumerate() {
            if !self.authored.limit_axes.contains(JointAxesMask::from(axis)) {
                continue;
            }
            let limits = self.authored.limits[axis as usize];
            let limits = [limits.min, limits.max];
            let part = |turn: DQuat| [turn.x, turn.y, turn.z][row];
            let clip = past(limits, part(clip), clip.w);
            let now = past(limits, part(now), now.w);
            for end in 0..2 {
                self.open[row][end] = self.open[row][end].min(now[end]).max(clip[end]);
            }
            let [below, above] = self.open[row];
            joint.set_limits(axis, [limits[0] - below, limits[1] + above]);
        }
    }
}

impl PhysicsState {
    /// Whether physics has any bone of an Animator.
    pub(crate) fn has_loose(&self) -> bool {
        !self.loose.is_empty()
    }

    /// Whether the write-back poses bodies from their parents' new poses.
    pub(super) fn poses_chains(&self) -> bool {
        self.chained_dynamic || self.has_loose()
    }

    /// Whether a character's own loose bone is in its way.
    pub(super) fn own_loose(&self, character: ColliderHandle, other: ColliderHandle) -> bool {
        self.loose.families.pass(character, other)
    }

    /// Make exactly `wanted` loose, given in hierarchy order, and aim each at
    /// its clip. A bone no longer wanted is Kinematic again and goes to where
    /// its object is. `dt` is the step the clip moved over, or 0.
    pub(crate) fn sync_loose(
        &mut self,
        wanted: &[LoosePose<'_>],
        frames: &LooseFrames<'_>,
        dt: f64,
    ) {
        if wanted.is_empty() && self.loose.is_empty() {
            return;
        }
        let mut old = std::mem::take(&mut self.loose.bodies);
        let mut bodies = Vec::with_capacity(wanted.len());
        let mut changed = false;
        for pose in wanted {
            let Some(&Some(slot)) = self.owner_to_body.get(pose.owner) else {
                continue;
            };
            let found = old.iter().position(|body| body.slot == slot);
            let (animator, above) = pose.character;
            let body = match found.map(|row| old.swap_remove(row)) {
                Some(body) => {
                    let above = above.filter(|&(_, sure)| sure || body.own);
                    let family = above.map_or(animator, |(above, _)| above);
                    changed |= body.family != family;
                    LooseBody { family, ..body }
                }
                None if self.let_go(slot) => {
                    changed = true;
                    let above = above.filter(|&(above, sure)| {
                        sure || self.around(above, animator, frames.hierarchy)
                    });
                    LooseBody {
                        slot,
                        family: above.map_or(animator, |(above, _)| above),
                        own: above.is_some(),
                        hold: self.holding_joint(pose.owner, frames.hierarchy),
                    }
                }
                None => continue,
            };
            bodies.push(body);
        }
        changed |= !old.is_empty();
        for body in old {
            self.take_back(body, frames);
        }
        self.loose.bodies = bodies;
        if changed {
            self.find_families(frames.hierarchy);
        }
        self.carry_placed(frames, dt);
        self.place(wanted, frames, dt);
        let loads = self.loads();
        let mut bodies = std::mem::take(&mut self.loose.bodies);
        for (body, load) in bodies.iter_mut().zip(loads) {
            let handle = self.body_slots[body.slot].handle;
            if let Some(rigid) = self.world.bodies.get_mut(handle) {
                rigid.wake_up(true);
            }
            let owner = self.body_slots[body.slot].owner_index;
            let pose = wanted.iter().find(|pose| pose.owner == owner);
            if let (Some(hold), Some(pose)) = (&mut body.hold, pose) {
                hold.load = load;
                self.aim(handle, hold, pose, wanted, frames, dt);
            }
        }
        self.loose.bodies = bodies;
    }

    /// Whether the body on `above` is a character's own, whose Animator is on
    /// `animator` below it: its first bone hangs from that body by a Joint, or
    /// is inside of one of its colliders. The character stands on a lift.
    fn around(&self, above: usize, animator: usize, hierarchy: &ObjectHierarchy) -> bool {
        let within = |owner: usize| {
            std::iter::successors(Some(owner), |&row| hierarchy.parents[row])
                .any(|row| row == animator)
        };
        let first = hierarchy
            .order
            .iter()
            .copied()
            .find(|&owner| within(owner) && self.body_of(owner).is_some());
        let bodies = first.and_then(|first| Some((first, self.body_of(first)?)));
        let Some(((first, bone), around)) = bodies.zip(self.body_of(above)) else {
            return false;
        };
        let at = self.world.bodies[bone].translation();
        self.joint_breaks
            .joints_of(first)
            .any(|(_, connected, _)| connected == above)
            || self.world.bodies[around].colliders().iter().any(|&handle| {
                let collider = &self.world.colliders[handle];
                !collider.is_sensor() && collider.shape().contains_point(collider.position(), at)
            })
    }

    /// Hand the body in `slot` to physics where it is, at the speed it has.
    fn let_go(&mut self, slot: usize) -> bool {
        let row = &mut self.body_slots[slot];
        if row.driven || row.body_type == RigidBodyType::Static {
            return false;
        }
        let Some(body) = self.world.bodies.get_mut(row.handle) else {
            return false;
        };
        row.loose = true;
        let colliders = body.colliders().to_vec();
        if row.body_type == RigidBodyType::Kinematic {
            // As it is built when Dynamic: the mass is shared out over the
            // solid colliders.
            let solid = colliders
                .iter()
                .filter(|&&handle| !self.world.colliders[handle].is_sensor())
                .count();
            for &handle in &colliders {
                let collider = &mut self.world.colliders[handle];
                let sensor = collider.is_sensor();
                collider.set_mass(if sensor { 0.0 } else { row.mass / solid as f64 });
            }
            if solid == 0 {
                body.set_additional_mass(row.mass, false);
            }
            let pose = *body.position();
            body.set_body_type(SimulatedType::Dynamic, true);
            body.set_position(pose, true);
            // An impulse in this same tick needs the mass now.
            body.recompute_mass_properties_from_colliders(&self.world.colliders);
        }
        for handle in colliders {
            let collider = &mut self.world.colliders[handle];
            collider.set_active_hooks(collider.active_hooks() | ActiveHooks::FILTER_CONTACT_PAIRS);
        }
        true
    }

    /// The Joint that holds the bone on `owner` to something above it, from
    /// the pose both bodies are in.
    fn holding_joint(&self, owner: usize, hierarchy: &ObjectHierarchy) -> Option<Hold> {
        let above = |object: usize| {
            std::iter::successors(hierarchy.parents[owner], |&row| hierarchy.parents[row])
                .any(|row| row == object)
        };
        let (component_id, connected, handle) =
            self.joint_breaks
                .joints_of(owner)
                .find(|&(_, connected, handle)| {
                    above(connected) && self.world.impulse_joints.get(handle).is_some()
                })?;
        let authored = self.world.impulse_joints.get(handle)?.data;
        let now = self.turn_between(owner, connected)?;
        Some(Hold {
            component_id: component_id.to_owned(),
            handle,
            connected,
            authored,
            bend: bend_of(&authored, frames_apart(&authored, now)),
            open: [[f64::INFINITY; 2]; 3],
            clip: None,
            turning: None,
            pull: None,
            load: DVec3::ZERO,
        })
    }

    fn body_of(&self, owner: usize) -> Option<RigidBodyHandle> {
        let slot = (*self.owner_to_body.get(owner)?)?;
        Some(self.body_slots[slot].handle)
    }

    /// How the body on `owner` is turned against the one on `connected`.
    fn turn_between(&self, owner: usize, connected: usize) -> Option<DQuat> {
        let turn = |object| {
            let body = self.world.bodies.get(self.body_of(object)?)?;
            Some(quat(body.rotation()))
        };
        Some((turn(connected)?.inverse() * turn(owner)?).normalize())
    }

    fn aim(
        &mut self,
        body: RigidBodyHandle,
        hold: &mut Hold,
        pose: &LoosePose<'_>,
        wanted: &[LoosePose<'_>],
        frames: &LooseFrames<'_>,
        dt: f64,
    ) {
        if self.world.impulse_joints.get(hold.handle).is_none() {
            // Broken, it falls free; put back by a save, it holds again.
            let back = self
                .joint_breaks
                .joints_of(pose.owner)
                .find(|(id, ..)| *id == hold.component_id)
                .map(|(.., handle)| handle)
                .filter(|&handle| self.world.impulse_joints.get(handle).is_some());
            let Some(back) = back else {
                self.drop_pull(hold);
                return;
            };
            hold.handle = back;
        }
        let Some(now) = self.turn_between(pose.owner, hold.connected) else {
            return;
        };
        // The clip's pose against the connected body, over the bones between
        // that have no body.
        let mut matrix = DMat4::IDENTITY;
        let mut clip = DQuat::IDENTITY;
        let mut row = pose.owner;
        while row != hold.connected {
            let local = wanted
                .iter()
                .find(|pose| pose.owner == row)
                .map_or(&frames.local[row], |pose| pose.clip);
            matrix = local.affine_matrix() * matrix;
            clip = rotation_of(local) * clip;
            let Some(parent) = frames.hierarchy.parents[row] else {
                return;
            };
            row = parent;
        }
        let clip = clip.normalize();
        let world = frames.matrices[hold.connected];
        let turned = frames.rotations[hold.connected].normalize();
        let bone = turned.inverse()
            * (world.transform_point3(matrix.w_axis.truncate()) - world.w_axis.truncate());
        let anchor = DVec3::from_array(hold.authored.local_frame1.translation.to_array());
        let at = bone + clip * anchor;
        if !at.is_finite() || !clip.is_finite() {
            return;
        }
        let rate = std::f64::consts::TAU * pose.pull;
        let follow = 1.0 - (-rate * dt).exp();
        if let Some(joint) = self.world.impulse_joints.get_mut(hold.handle, true) {
            hold.aim(&mut joint.data, clip, at, now, follow);
        }
        // The clip's own turning, so a moving clip is not trailed. Of the last
        // two ticks the slower: a cut to another pose is no turning.
        let turning = hold
            .clip
            .replace(clip)
            .filter(|_| dt > 0.0)
            .map(|before| short((before.inverse() * clip).normalize()).to_scaled_axis() / dt);
        let before = std::mem::replace(&mut hold.turning, turning);
        let turning = turning.map_or(DVec3::ZERO, |now| {
            before
                .filter(|before| before.length_squared() < now.length_squared())
                .unwrap_or(now)
        });
        if pose.pull <= 0.0 {
            self.drop_pull(hold);
            return;
        }
        let handle = *hold.pull.get_or_insert_with(|| {
            let mut pull = GenericJoint::new(JointAxesMask::empty());
            pull.set_contacts_enabled(hold.authored.contacts_enabled);
            let connected = self.body_slots
                [self.owner_to_body[hold.connected].expect("a hold has two bodies")]
            .handle;
            self.world
                .impulse_joints
                .insert(body, connected, pull, true)
        });
        let Some(joint) = self.world.impulse_joints.get_mut(handle, true) else {
            return;
        };
        joint.data.local_frame2 = Pose::from_parts(Vector::ZERO, rotation(clip));
        for (axis, (turning, load)) in ANGLES
            .into_iter()
            .zip(turning.to_array().into_iter().zip(hold.load.to_array()))
        {
            joint
                .data
                .set_motor_model(axis, MotorModel::ForceBased)
                .set_motor(axis, 0.0, -turning, load * rate * rate, load * 2.0 * rate);
        }
    }

    /// What each loose bone's pull has to turn: the inertia about its Joint,
    /// along its own axes, of the bone and of every loose one that hangs from
    /// it. A pull that knows only its own bone cannot hold up what is below.
    fn loads(&self) -> Vec<DVec3> {
        let bodies = &self.loose.bodies;
        let row_of: HashMap<usize, usize> = bodies
            .iter()
            .enumerate()
            .map(|(row, body)| (body.slot, row))
            .collect();
        let mut loads = vec![DVec3::ZERO; bodies.len()];
        for start in 0..bodies.len() {
            let handle = self.body_slots[bodies[start].slot].handle;
            let Some(hangs) = self.world.bodies.get(handle) else {
                continue;
            };
            let own = hangs.mass_properties().local_mprops;
            let mass = own.mass();
            let centre = DVec3::from_array(hangs.center_of_mass().to_array());
            let principal = DVec3::from_array(own.principal_inertia().to_array());
            let along = quat(hangs.rotation()) * quat(&own.principal_inertia_local_frame);
            let mut row = Some(start);
            while let Some(at) = row {
                let slot = &self.body_slots[bodies[at].slot];
                let (Some(hold), Some(rigid)) =
                    (&bodies[at].hold, self.world.bodies.get(slot.handle))
                else {
                    break;
                };
                let turned = quat(rigid.rotation());
                let anchor = DVec3::from_array(rigid.translation().to_array())
                    + turned * DVec3::from_array(hold.authored.local_frame1.translation.to_array());
                let arm = centre - anchor;
                for (axis, load) in [DVec3::X, DVec3::Y, DVec3::Z]
                    .into_iter()
                    .zip(loads[at].as_mut().iter_mut())
                {
                    let axis = turned * axis;
                    let part = along.inverse() * axis;
                    *load += mass * arm.cross(axis).length_squared()
                        + (principal * part * part).element_sum();
                }
                row =
                    self.owner_to_body[hold.connected].and_then(|slot| row_of.get(&slot).copied());
            }
        }
        loads
    }

    fn drop_pull(&mut self, hold: &mut Hold) {
        if let Some(pull) = hold.pull.take() {
            self.world.impulse_joints.remove(pull, true);
        }
    }

    /// Give a bone back to the clip: Kinematic again, on its way to where its
    /// object is, with its Joint as the scene has it.
    fn take_back(&mut self, mut body: LooseBody, frames: &LooseFrames<'_>) {
        if let Some(hold) = &mut body.hold {
            self.drop_pull(hold);
            let joint = match self.world.impulse_joints.get_mut(hold.handle, true) {
                Some(joint) => Some(&mut joint.data),
                // Kept to be put back by a save.
                None => self.joint_breaks.removed_mut(&hold.component_id),
            };
            if let Some(joint) = joint {
                joint.local_frame2 = hold.authored.local_frame2;
                joint.limits = hold.authored.limits;
            }
        }
        let row = &mut self.body_slots[body.slot];
        row.loose = false;
        let Some(rigid) = self.world.bodies.get_mut(row.handle) else {
            return;
        };
        if row.body_type == RigidBodyType::Kinematic {
            rigid.set_body_type(SimulatedType::KinematicPositionBased, true);
            let owner = row.owner_index;
            let next = pose_from_world(frames.matrices[owner], frames.rotations[owner])
                .unwrap_or(*rigid.position());
            rigid.set_next_kinematic_position(next);
        }
        for &handle in rigid.colliders() {
            let collider = &mut self.world.colliders[handle];
            collider.set_active_hooks(collider.active_hooks() - ActiveHooks::FILTER_CONTACT_PAIRS);
        }
    }

    /// Note which colliders each character with loose bones has.
    fn find_families(&mut self, hierarchy: &ObjectHierarchy) {
        let mut families = Families::default();
        for body in &self.loose.bodies {
            let family = families
                .members
                .iter()
                .position(|(root, _)| *root == body.family)
                .unwrap_or_else(|| {
                    let within = |owner: usize| {
                        std::iter::successors(Some(owner), |&row| hierarchy.parents[row])
                            .any(|row| row == body.family)
                    };
                    let members = self
                        .collider_to_owner
                        .iter()
                        .filter(|(_, &owner)| within(owner))
                        .map(|(&handle, _)| handle)
                        .collect();
                    families.members.push((body.family, members));
                    families.members.len() - 1
                });
            let Some(rigid) = self.world.bodies.get(self.body_slots[body.slot].handle) else {
                continue;
            };
            for &handle in rigid.colliders() {
                families.loose.insert(handle, family);
            }
        }
        self.loose.families = families;
    }

    /// The body a loose bone moves with: the one its Joint hangs from, or the
    /// nearest above it.
    fn holder(&self, body: &LooseBody, hierarchy: &ObjectHierarchy) -> Option<usize> {
        if let Some(hold) = &body.hold {
            return self.owner_to_body[hold.connected];
        }
        let owner = self.body_slots[body.slot].owner_index;
        std::iter::successors(hierarchy.parents[owner], |&row| hierarchy.parents[row])
            .find_map(|row| self.owner_to_body[row])
    }

    /// Take loose bones along with a character that was placed somewhere else
    /// or turned about at once, instead of dragging them there. One that goes
    /// on like that is moving: its loose bones get its speed.
    fn carry_placed(&mut self, frames: &LooseFrames<'_>, dt: f64) {
        let old = std::mem::take(&mut self.loose.strides);
        let mut strides: Vec<Stride> = Vec::new();
        let mut moves: HashMap<usize, Taken> = HashMap::new();
        for row in 0..self.loose.bodies.len() {
            let Some(holder) = self.holder(&self.loose.bodies[row], frames.hierarchy) else {
                continue;
            };
            let new = !strides.iter().any(|stride| stride.slot == holder);
            if new && !self.body_slots[holder].loose {
                let last = old.iter().find(|stride| stride.slot == holder).copied();
                if let Some((stride, taken)) = self.stride(holder, last, dt) {
                    strides.push(stride);
                    moves.extend(taken.map(|taken| (holder, taken)));
                }
            }
            let Some(taken) = moves.get(&holder).copied() else {
                continue;
            };
            let slot = self.loose.bodies[row].slot;
            moves.insert(slot, taken);
            let handle = self.body_slots[slot].handle;
            if let Some(body) = self.world.bodies.get_mut(handle) {
                if let Some(by) = taken.by {
                    let speed = Vector::from_array(taken.speed.to_array());
                    let linear = speed + by.rotation * (body.linvel() - speed);
                    let angular = by.rotation * body.angvel();
                    body.set_position(by * *body.position(), true);
                    body.set_linvel(linear, true);
                    body.set_angvel(angular, true);
                }
                let faster = Vector::from_array(taken.faster.to_array());
                body.set_linvel(body.linvel() + faster, true);
            }
        }
        self.loose.strides = strides;
    }

    /// How the Kinematic body in `slot` goes this tick, and what that does to
    /// the loose bones on it. One that is placed arrives there at the speed it
    /// had.
    fn stride(
        &mut self,
        slot: usize,
        last: Option<Stride>,
        dt: f64,
    ) -> Option<(Stride, Option<Taken>)> {
        let body = self.world.bodies.get_mut(self.body_slots[slot].handle)?;
        if !body.is_kinematic() {
            return None;
        }
        let vector = |value: Vector| DVec3::from_array(value.to_array());
        let mut stride = last.unwrap_or_else(|| {
            let speed = vector(body.velocity_at_point(body.translation()));
            Stride {
                slot,
                speed,
                asked: speed,
                placed: false,
            }
        });
        let (from, to) = (*body.position(), *body.next_position());
        let step = vector(to.translation - from.translation);
        let asked = if dt > 0.0 { step / dt } else { stride.asked };
        let far = (step - stride.speed * dt).length() > PLACED_DISTANCE;
        let turned = quat(&from.rotation).angle_between(quat(&to.rotation)) > PLACED_TURN;
        let goes_on = stride.placed
            && dt > 0.0
            && !turned
            && ((asked - stride.asked) * dt).length() <= PLACED_DISTANCE;
        let mut taken = Taken {
            by: None,
            speed: stride.speed,
            faster: DVec3::ZERO,
        };
        let placed = (far || turned) && !goes_on;
        let taken = if placed {
            let mut home = to;
            home.translation -= Vector::from_array((stride.speed * dt).to_array());
            body.set_position(home, true);
            body.set_next_kinematic_position(to);
            taken.by = Some(home * from.inverse());
            Some(taken)
        } else if far {
            taken.faster = asked - stride.speed;
            Some(taken)
        } else {
            None
        };
        if !placed && dt > 0.0 {
            stride.speed = asked;
        }
        stride.asked = asked;
        stride.placed = placed;
        Some((stride, taken))
    }

    /// Put bones a save brought back where their objects are, at the speed
    /// they had, and start their Joints from there.
    fn place(&mut self, wanted: &[LoosePose<'_>], frames: &LooseFrames<'_>, dt: f64) {
        let mut placed = HashSet::new();
        for pose in wanted {
            let (Some((linear, angular)), Some(Some(slot))) =
                (pose.placed, self.owner_to_body.get(pose.owner))
            else {
                continue;
            };
            let at = pose_from_world(frames.matrices[pose.owner], frames.rotations[pose.owner]);
            let body = self.world.bodies.get_mut(self.body_slots[*slot].handle);
            if let (Some(body), Ok(at)) = (body, at) {
                body.set_position(at, true);
                body.set_linvel(vector(linear), true);
                body.set_angvel(vector(angular), true);
                placed.insert(*slot);
            }
        }
        if placed.is_empty() {
            return;
        }
        self.arrive(&placed, frames, dt);
        let mut bodies = std::mem::take(&mut self.loose.bodies);
        for body in bodies.iter_mut().filter(|body| placed.contains(&body.slot)) {
            let owner = self.body_slots[body.slot].owner_index;
            if let Some(hold) = &mut body.hold {
                if let Some(now) = self.turn_between(owner, hold.connected) {
                    hold.bend = bend_of(&hold.authored, frames_apart(&hold.authored, now));
                }
                hold.open = [[f64::INFINITY; 2]; 3];
                hold.clip = None;
                hold.turning = None;
            }
        }
        self.loose.bodies = bodies;
    }

    /// Bring what the loose bodies `moved` hang from to its new place in this
    /// tick, at the speed it had.
    fn arrive(&mut self, moved: &HashSet<usize>, frames: &LooseFrames<'_>, dt: f64) {
        let holders: HashSet<usize> = self
            .loose
            .bodies
            .iter()
            .filter(|body| moved.contains(&body.slot))
            .filter_map(|body| self.holder(body, frames.hierarchy))
            .collect();
        for stride in self
            .loose
            .strides
            .iter()
            .filter(|stride| holders.contains(&stride.slot))
        {
            let body = self
                .world
                .bodies
                .get_mut(self.body_slots[stride.slot].handle);
            if let Some(body) = body {
                let next = *body.next_position();
                let mut home = next;
                home.translation -= Vector::from_array((stride.speed * dt).to_array());
                body.set_position(home, true);
                body.set_next_kinematic_position(next);
            }
        }
    }

    /// After a rebuild: bones loose before are loose again, exactly where
    /// they were and as fast, and what they hang from is where it was too,
    /// on its way to its new place.
    pub(super) fn adopt_loose(&mut self, previous: &Self, hierarchy: &ObjectHierarchy) {
        if previous.loose.is_empty() {
            return;
        }
        let mut bodies = Vec::new();
        for old in &previous.loose.bodies {
            let was = &previous.body_slots[old.slot];
            let Some(&slot) = self.component_to_body.get(&was.component_id) else {
                continue;
            };
            let Some(old_body) = previous.world.bodies.get(was.handle) else {
                continue;
            };
            if !self.let_go(slot) {
                continue;
            }
            let owner = self.body_slots[slot].owner_index;
            if let Some(body) = self.world.bodies.get_mut(self.body_slots[slot].handle) {
                body.set_position(*old_body.position(), true);
                body.set_linvel(old_body.linvel(), true);
                body.set_angvel(old_body.angvel(), true);
            }
            let hold = self
                .holding_joint(owner, hierarchy)
                .map(|next| match &old.hold {
                    Some(hold) if hold.component_id == next.component_id => Hold {
                        bend: hold.bend,
                        open: hold.open,
                        clip: hold.clip,
                        turning: hold.turning,
                        ..next
                    },
                    _ => next,
                });
            bodies.push(LooseBody {
                slot,
                // Found by the next `sync_loose`, which every tick makes.
                family: owner,
                own: old.own,
                hold,
            });
        }
        bodies.sort_by_key(|body| body.slot);
        let mut strides: Vec<Stride> = Vec::new();
        for body in &bodies {
            let Some(slot) = self.holder(body, hierarchy) else {
                continue;
            };
            let row = &self.body_slots[slot];
            let Some(&old_slot) = previous.component_to_body.get(&row.component_id) else {
                continue;
            };
            let known = strides.iter().any(|stride| stride.slot == slot);
            let stride = previous
                .loose
                .strides
                .iter()
                .find(|stride| stride.slot == old_slot && !known);
            strides.extend(stride.map(|stride| Stride { slot, ..*stride }));
            let Some(old) = previous
                .world
                .bodies
                .get(previous.body_slots[old_slot].handle)
            else {
                continue;
            };
            let Some(rigid) = self.world.bodies.get_mut(row.handle) else {
                continue;
            };
            if rigid.is_kinematic() && !row.loose {
                let next = *rigid.position();
                rigid.set_position(*old.position(), true);
                rigid.set_next_kinematic_position(next);
            }
        }
        self.loose.bodies = bodies;
        self.loose.strides = strides;
        self.find_families(hierarchy);
    }

    /// The owners of every two colliders in contact.
    #[cfg(test)]
    pub(crate) fn touching(&self) -> Vec<(usize, usize)> {
        let owner = |handle| self.collider_to_owner[handle];
        self.world
            .narrow_phase
            .contact_pairs()
            .filter(|pair| pair.has_any_active_contact())
            .map(|pair| (owner(&pair.collider1), owner(&pair.collider2)))
            .collect()
    }

    /// Whether the body with this component ID is a loose bone's.
    #[cfg(test)]
    pub(crate) fn is_loose(&self, component_id: &str) -> bool {
        self.component_to_body
            .get(component_id)
            .is_some_and(|&slot| self.body_slots[slot].loose)
    }
}
