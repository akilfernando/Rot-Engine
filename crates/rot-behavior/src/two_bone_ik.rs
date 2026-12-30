//! Two Bone IK in Play: after animation, root motion, scripts, Nav Agents and
//! Net Sync have written this tick's local poses, each chain's upper and
//! middle bones turn so its end bone lands on the target.
//!
//! The solve starts from the tick's animated pose. A chain bone that nothing
//! wrote this tick still holds the previous tick's solved pose; it is put
//! back to the animated pose it was solved from, so a weight below 1 does
//! not creep toward the target tick by tick without an Animator.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3, EulerRot};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::Transform;

use super::look_at::{self, LookAtRuntime};
use super::physics::PhysicsState;
use super::same_transform;

/// Why a script may not move a chain bone.
pub(crate) const PROTECTED: &str =
    "a Two Bone IK bends this Transform after animation; move its target instead";

/// Shorter than this is treated as zero length.
const EPSILON: f64 = 1e-9;

/// World positions of a chain and what it reaches for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Reach {
    pub(crate) root: DVec3,
    pub(crate) mid: DVec3,
    pub(crate) end: DVec3,
    pub(crate) target: DVec3,
    pub(crate) pole: Option<DVec3>,
}

/// World-space turns that solve a chain: `mid` turns the lower bone about
/// the middle joint, then `root` turns the whole limb about the root joint.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Turns {
    pub(crate) root: DQuat,
    pub(crate) mid: DQuat,
}

impl Turns {
    const NONE: Self = Self {
        root: DQuat::IDENTITY,
        mid: DQuat::IDENTITY,
    };
}

/// Solve a two-bone chain. Bone lengths come from the pose and never change.
/// A target beyond reach straightens the limb toward it; one nearer than
/// the two lengths allow folds it as far as it goes, on the same side.
/// Without a pole the middle joint bends in the plane of the given pose;
/// with one, the limb turns about the root-to-target line until the middle
/// joint faces the pole.
pub(crate) fn solve(reach: &Reach) -> Turns {
    let upper = reach.mid - reach.root;
    let lower = reach.end - reach.mid;
    let (upper_length, lower_length) = (upper.length(), lower.length());
    let to_target = reach.target - reach.root;
    if !(upper_length > EPSILON && lower_length > EPSILON)
        || !to_target.is_finite()
        || !upper.is_finite()
        || !lower.is_finite()
    {
        return Turns::NONE;
    }
    let distance = to_target.length().clamp(
        (upper_length - lower_length).abs(),
        upper_length + lower_length,
    );
    // The interior angle at the middle joint, now and as the law of cosines
    // needs it for the distance.
    let back = -upper;
    let current = back.angle_between(lower);
    let cosine = (upper_length * upper_length + lower_length * lower_length - distance * distance)
        / (2.0 * upper_length * lower_length);
    let wanted = cosine.clamp(-1.0, 1.0).acos();
    let axis = bend_axis(back, lower, reach);
    let mid = DQuat::from_axis_angle(axis, wanted - current);
    let end = reach.mid + mid * lower;
    let mut root = DQuat::IDENTITY;
    let limb = end - reach.root;
    if to_target.length() > EPSILON && limb.length() > EPSILON {
        root = DQuat::from_rotation_arc(limb.normalize(), to_target.normalize());
    }
    if let Some(pole) = reach.pole.filter(|_| to_target.length() > EPSILON) {
        let line = to_target.normalize();
        let across = |vector: DVec3| vector - line * vector.dot(line);
        let elbow = across(root * upper);
        let toward = across(pole - reach.root);
        if elbow.length() > EPSILON && toward.length() > EPSILON {
            let angle = line.dot(elbow.cross(toward)).atan2(elbow.dot(toward));
            root = DQuat::from_axis_angle(line, angle) * root;
        }
    }
    Turns {
        root: root.normalize(),
        mid: mid.normalize(),
    }
}

/// [`solve`] for a limb of a flat picture, whose bones only turn about
/// `normal`. The target and pole count where they are over the picture's
/// plane. The pole picks the side the middle joint bends to; without one it
/// keeps the side of the given pose, and a straight limb bends its lower
/// bone counterclockwise as seen from where `normal` points.
pub(crate) fn solve_flat(reach: &Reach, normal: DVec3) -> Turns {
    let Some(normal) = normal.try_normalize() else {
        return Turns::NONE;
    };
    let flat = |vector: DVec3| vector - normal * vector.dot(normal);
    // From one direction to another, about the normal.
    let angle = |from: DVec3, to: DVec3| normal.dot(from.cross(to)).atan2(from.dot(to));
    let upper = flat(reach.mid - reach.root);
    let lower = flat(reach.end - reach.mid);
    let to_target = flat(reach.target - reach.root);
    let (upper_length, lower_length) = (upper.length(), lower.length());
    if !(upper_length > EPSILON && lower_length > EPSILON) || !to_target.is_finite() {
        return Turns::NONE;
    }
    let distance = to_target.length().clamp(
        (upper_length - lower_length).abs(),
        upper_length + lower_length,
    );
    let cosine = (upper_length * upper_length + lower_length * lower_length - distance * distance)
        / (2.0 * upper_length * lower_length);
    let bend = std::f64::consts::PI - cosine.clamp(-1.0, 1.0).acos();
    let current = angle(upper, lower);
    // The middle joint is on the far side of the line from the way the
    // lower bone turns.
    let toward_pole = reach
        .pole
        .map(|pole| angle(to_target, flat(pole - reach.root)))
        .filter(|side| side.abs() > 1e-6 && side.abs() < std::f64::consts::PI - 1e-6);
    let side = match toward_pole {
        Some(side) => -side.signum(),
        None if current < -1e-6 => -1.0,
        None => 1.0,
    };
    let mid = DQuat::from_axis_angle(normal, side * bend - current);
    let limb = upper + mid * lower;
    let root = if to_target.length() > EPSILON && limb.length() > EPSILON {
        DQuat::from_axis_angle(normal, angle(limb, to_target))
    } else {
        DQuat::IDENTITY
    };
    Turns { root, mid }
}

/// The axis the middle joint bends about: the pose's own when the limb is
/// bent, otherwise one across the limb (toward the pole when there is one;
/// the pole step then turns the bend to face it).
fn bend_axis(back: DVec3, lower: DVec3, reach: &Reach) -> DVec3 {
    let axis = back.cross(lower);
    if axis.length_squared() > 1e-12 * back.length_squared() * lower.length_squared() {
        return axis.normalize();
    }
    if let Some(pole) = reach.pole {
        let toward = back.cross(pole - reach.mid);
        if toward.length_squared() > 1e-12 * back.length_squared() {
            return toward.normalize();
        }
    }
    lower.normalize().any_orthonormal_vector()
}

pub(crate) fn rotation_of(transform: &Transform) -> DQuat {
    let [x, y, z] = transform.rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x)
}

pub(crate) fn with_rotation(transform: &Transform, rotation: DQuat) -> Transform {
    let (z, y, x) = rotation.normalize().to_euler(EulerRot::ZYX);
    Transform {
        rotation: [x as f32, y as f32, z as f32],
        ..transform.clone()
    }
}

/// The world matrix and rotation of `index` from staged local poses, walking
/// its parents. Rotations compose as the hierarchy composes them.
pub(crate) fn staged_world(
    local: &[Transform],
    parents: &[Option<usize>],
    index: usize,
) -> (DMat4, DQuat) {
    let mut matrix = local[index].affine_matrix();
    let mut rotation = rotation_of(&local[index]);
    let mut parent = parents[index];
    while let Some(row) = parent {
        matrix = local[row].affine_matrix() * matrix;
        rotation = rotation_of(&local[row]) * rotation;
        parent = parents[row];
    }
    (matrix, rotation)
}

/// Solve one chain in place on `pose` (upper, middle, end local poses).
/// `parent` is the world matrix and rotation of the upper bone's parent;
/// `target_rotation` is used when the end matches the target's rotation;
/// `plane` is the way a flat picture's bones face, else none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn solve_locals(
    pose: &mut [Transform; 3],
    parent: (DMat4, DQuat),
    target: DVec3,
    target_rotation: Option<DQuat>,
    pole: Option<DVec3>,
    plane: Option<DVec3>,
    weight: f64,
) {
    if weight <= 0.0 {
        return;
    }
    let weight = weight.min(1.0);
    let (parent_matrix, parent_rotation) = parent;
    let root_matrix = parent_matrix * pose[0].affine_matrix();
    let mid_matrix = root_matrix * pose[1].affine_matrix();
    let end_matrix = mid_matrix * pose[2].affine_matrix();
    let local = [0, 1, 2].map(|bone| rotation_of(&pose[bone]));
    let root_world = parent_rotation * local[0];
    let mid_world = root_world * local[1];
    let end_world = mid_world * local[2];
    let reach = Reach {
        root: root_matrix.w_axis.truncate(),
        mid: mid_matrix.w_axis.truncate(),
        end: end_matrix.w_axis.truncate(),
        target,
        pole,
    };
    let turns = plane.map_or_else(|| solve(&reach), |normal| solve_flat(&reach, normal));
    let solved_root = parent_rotation.inverse() * turns.root * root_world;
    let solved_mid = root_world.inverse() * turns.mid * mid_world;
    let root = local[0].slerp(solved_root, weight);
    let mid = local[1].slerp(solved_mid, weight);
    pose[0] = with_rotation(&pose[0], root);
    pose[1] = with_rotation(&pose[1], mid);
    if let Some(target_rotation) = target_rotation {
        let wanted = end_world.slerp(target_rotation, weight);
        let blended_mid = parent_rotation * root * mid;
        pose[2] = with_rotation(&pose[2], blended_mid.inverse() * wanted);
    }
}

/// Stick to Ground on one chain, resolved in the running population.
#[derive(Clone, Debug)]
struct Ground {
    reach_up: f64,
    reach_down: f64,
    lifted_above: f64,
    hips: Option<usize>,
    /// The character the foot belongs to: its origin is the foot's own
    /// ground, and the ray passes through its colliders.
    character: usize,
}

/// One Two Bone IK component in the running population.
#[derive(Clone, Debug)]
struct Chain {
    id: String,
    /// Upper, middle and end bone object indices.
    bones: [usize; 3],
    target: Option<usize>,
    pole: Option<usize>,
    weight: f32,
    match_rotation: bool,
    enabled: bool,
    /// The sprite whose 2D rig the bones bend, so they stay in its plane.
    sprite: Option<usize>,
    /// A bone has an enabled Dynamic Rigid Body: physics poses the chain,
    /// as in a ragdoll, so the chain is not solved and not protected.
    physics: bool,
    ground: Option<Ground>,
}

impl Chain {
    fn active(&self) -> bool {
        self.enabled && !self.physics
    }
}

/// The pose a chain was last solved from and the pose it wrote.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Memory {
    animated: [Transform; 3],
    solved: [Transform; 3],
}

/// The hips' animated pose and the lowered pose written over it.
#[derive(Clone, Debug, PartialEq)]
struct Lowered {
    animated: Transform,
    solved: Transform,
}

/// Weights scripts have set, by component ID; Look At weights share it.
pub(crate) type Weights = BTreeMap<String, f32>;

/// Why a script may not move the hips Stick to Ground lowers.
pub(crate) const HIPS_PROTECTED: &str =
    "a Two Bone IK lowers these hips after animation to plant its feet";

#[derive(Clone, Debug, Default)]
pub(crate) struct TwoBoneIkRuntime {
    /// In hierarchy order, so a chain below another sees its result.
    chains: Arc<[Chain]>,
    memory: Vec<Option<Memory>>,
    weights: Arc<Weights>,
    /// Hips lowered for Stick to Ground, by object ID and index.
    hips: Arc<[(String, usize)]>,
    lowered: Vec<Option<Lowered>>,
    looks: LookAtRuntime,
}

/// One tick's solve, committed with the tick.
pub(crate) struct Staged {
    memory: Vec<Option<Memory>>,
    weights: Option<Arc<Weights>>,
    lowered: Vec<Option<Lowered>>,
    looks: Option<look_at::Staged>,
    /// Whether any chain bone's pose changed.
    pub(crate) moved: bool,
}

/// What one tick's solve reads besides the poses.
pub(crate) struct PoseTick<'a> {
    pub(crate) committed: &'a [Transform],
    pub(crate) parents: &'a [Option<usize>],
    /// This tick's script weights.
    pub(crate) weights: Option<&'a Weights>,
    /// This tick's script and restore changes to Look At.
    pub(crate) looks: Option<&'a look_at::Writes>,
    /// The committed physics world, for Stick to Ground.
    pub(crate) physics: Option<&'a PhysicsState>,
    /// Seconds the tick advances; 0 when it does not.
    pub(crate) dt: f64,
    /// How much of its weight a chain starting at, or a Look At on, this
    /// object has: less than 1 while its Animator blends from a captured
    /// pose, which already holds the last solve.
    pub(crate) ease: &'a dyn Fn(usize) -> f64,
}

/// Where a chain on the ground puts its end bone this tick.
#[derive(Clone, Copy, Debug)]
struct Goal {
    position: DVec3,
    rotation: Option<DQuat>,
    /// How far the foot is below its animated height, times the weight.
    drop: f64,
}

/// Whether `object` is `root` or below it.
fn under(parents: &[Option<usize>], object: usize, root: usize) -> bool {
    std::iter::successors(Some(object), |&row| parents.get(row).copied().flatten())
        .any(|row| row == root)
}

/// The character a chain on the ground belongs to: the highest object
/// above it with an Animator, Character Controller or Rigid Body, else the
/// topmost object above it.
fn character(scene: &ComponentScene, parents: &[Option<usize>], root: usize) -> usize {
    let mut found = None;
    let mut top = root;
    for row in std::iter::successors(Some(root), |&row| parents[row]) {
        top = row;
        let body = scene.objects[row].components.iter().any(|component| {
            matches!(
                component.kind,
                Component::Animator { .. }
                    | Component::CharacterController { .. }
                    | Component::RigidBody { .. }
            )
        });
        if body {
            found = Some(row);
        }
    }
    found.unwrap_or(top)
}

impl TwoBoneIkRuntime {
    pub(crate) fn new(
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        indices: &HashMap<String, usize>,
    ) -> Self {
        let mut runtime = Self::default();
        runtime.sync(scene, hierarchy, indices);
        runtime
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.chains.is_empty() && self.looks.is_empty()
    }

    /// Rebuild the chains for a changed population or authored components.
    /// Memory and script weights carry over by component ID; `reauthored`
    /// components drop the weight a script gave them.
    pub(crate) fn sync(
        &mut self,
        scene: &ComponentScene,
        hierarchy: &ObjectHierarchy,
        indices: &HashMap<String, usize>,
    ) {
        let mut rank = vec![0; hierarchy.order.len()];
        for (position, &index) in hierarchy.order.iter().enumerate() {
            rank[index] = position;
        }
        let mut chains = Vec::new();
        let flat = rot_scene::sprite_rig::bone_sprites(scene);
        for (owner, object) in scene.objects.iter().enumerate() {
            for component in &object.components {
                let Component::TwoBoneIk(ik) = &component.kind else {
                    continue;
                };
                let Some(bones) = rot_scene::two_bone_ik::chain(owner, &hierarchy.parents) else {
                    continue;
                };
                let find =
                    |id: &Option<String>| id.as_ref().and_then(|id| indices.get(id).copied());
                let physics = bones.iter().any(|&bone| {
                    scene.objects[bone].components.iter().any(|part| {
                        part.enabled
                            && matches!(
                                part.kind,
                                Component::RigidBody {
                                    body_type: rot_scene::RigidBodyType::Dynamic,
                                    ..
                                }
                            )
                    })
                });
                let ground = ik.stick_to_ground.as_ref().map(|ground| Ground {
                    reach_up: f64::from(ground.reach_up),
                    reach_down: f64::from(ground.reach_down),
                    lifted_above: f64::from(ground.lifted_above),
                    hips: find(&ground.hips),
                    character: character(scene, &hierarchy.parents, bones[0]),
                });
                chains.push(Chain {
                    id: component.id.clone(),
                    bones,
                    target: find(&ik.target),
                    pole: find(&ik.pole),
                    weight: ik.weight,
                    match_rotation: ik.match_rotation,
                    enabled: component.enabled,
                    sprite: (bones[..2].iter())
                        .find_map(|&bone| flat.get(scene.objects[bone].id.as_str()).copied()),
                    physics,
                    ground,
                });
            }
        }
        chains.sort_by_key(|chain| rank[chain.bones[0]]);
        let previous: HashMap<&str, &Option<Memory>> = self
            .chains
            .iter()
            .zip(&self.memory)
            .map(|(chain, memory)| (chain.id.as_str(), memory))
            .collect();
        let memory = chains
            .iter()
            .map(|chain| {
                previous
                    .get(chain.id.as_str())
                    .and_then(|memory| (*memory).clone())
            })
            .collect();
        let mut hips: Vec<usize> = chains
            .iter()
            .filter_map(|chain| chain.ground.as_ref()?.hips)
            .collect();
        hips.sort_by_key(|&row| rank[row]);
        hips.dedup();
        let previous: HashMap<&str, &Option<Lowered>> = self
            .hips
            .iter()
            .zip(&self.lowered)
            .map(|((id, _), lowered)| (id.as_str(), lowered))
            .collect();
        self.lowered = hips
            .iter()
            .map(|&row| {
                previous
                    .get(scene.objects[row].id.as_str())
                    .and_then(|lowered| (*lowered).clone())
            })
            .collect();
        self.hips = hips
            .into_iter()
            .map(|row| (scene.objects[row].id.clone(), row))
            .collect();
        self.looks.sync(scene, hierarchy, indices);
        let known = |id: &String| chains.iter().any(|chain| &chain.id == id) || self.looks.has(id);
        if self.weights.keys().any(|id| !known(id)) {
            Arc::make_mut(&mut self.weights).retain(|id, _| known(id));
        }
        self.chains = chains.into();
        self.memory = memory;
    }

    /// An authored edit in Play replaces the weight, and a Look At's
    /// target, a script set.
    pub(crate) fn forget_weight(&mut self, id: &str) {
        if self.weights.contains_key(id) {
            Arc::make_mut(&mut self.weights).remove(id);
        }
        self.looks.forget_target(id);
    }

    pub(crate) fn weights(&self) -> &Arc<Weights> {
        &self.weights
    }

    /// What scripts and saves changed on Look At components.
    pub(crate) fn looks(&self) -> &Arc<look_at::Shared> {
        self.looks.shared()
    }

    /// The bones scripts may not move, each with the reason.
    pub(crate) fn protected(&self) -> impl Iterator<Item = (usize, &'static str)> + '_ {
        let chains = self
            .chains
            .iter()
            .filter(|chain| chain.active())
            .flat_map(|chain| chain.bones.map(|bone| (bone, PROTECTED)));
        let hips = self
            .chains
            .iter()
            .filter(|chain| chain.active())
            .filter_map(|chain| chain.ground.as_ref()?.hips)
            .map(|row| (row, HIPS_PROTECTED));
        let looks = self.looks.protected().map(|row| (row, look_at::PROTECTED));
        chains.chain(hips).chain(looks)
    }

    /// The pose `object` had before the last solve, when `pose` is what that
    /// solve gave it, and `pose` otherwise.
    pub(crate) fn unsolved(&self, object: usize, pose: &Transform) -> Transform {
        let mut pose = pose.clone();
        let mut take_off = |solved: &Transform, animated: &Transform| {
            if same_transform(&pose, solved) {
                pose.clone_from(animated);
            }
        };
        // The last writer first.
        for (chain, memory) in self.chains.iter().zip(&self.memory).rev() {
            let bone = chain.bones.iter().position(|&bone| bone == object);
            if let Some((bone, memory)) = bone.zip(memory.as_ref()) {
                take_off(&memory.solved[bone], &memory.animated[bone]);
            }
        }
        for ((_, hips), held) in self.hips.iter().zip(&self.lowered) {
            if let Some(held) = held.as_ref().filter(|_| *hips == object) {
                take_off(&held.solved, &held.animated);
            }
        }
        self.looks.each_turned(object, &mut take_off);
        pose
    }

    /// Where each chain on the ground puts its end bone, from its pose with
    /// the last solve taken off, and whether a pose changed. Restores the
    /// hips and those chains' bones in `staged` and lowers the hips.
    fn ground_goals(
        &self,
        tick: &PoseTick,
        weights: &Weights,
        enabled: &impl Fn(usize) -> bool,
        memory: &mut [Option<Memory>],
        lowered: &mut [Option<Lowered>],
        staged: &mut Option<Vec<Transform>>,
    ) -> (Vec<Option<Goal>>, bool) {
        let committed = tick.committed;
        let mut wrote = false;
        let mut put = |staged: &mut Option<Vec<Transform>>, row: usize, pose: &Transform| {
            if !same_transform(&staged.as_deref().unwrap_or(committed)[row], pose) {
                staged.get_or_insert_with(|| committed.to_vec())[row] = pose.clone();
                wrote = true;
            }
        };
        let held_solve = |staged: &Option<Vec<Transform>>, row: usize, solved: &Transform| {
            same_transform(&staged.as_deref().unwrap_or(committed)[row], solved)
        };
        for ((_, row), held) in self.hips.iter().zip(lowered.iter_mut()) {
            if let Some(held) = held.take() {
                if held_solve(staged, *row, &held.solved) {
                    put(staged, *row, &held.animated);
                }
            }
        }
        let mut goals = vec![None; self.chains.len()];
        for ((chain, memory), goal) in self.chains.iter().zip(memory).zip(&mut goals) {
            let Some(ground) = &chain.ground else {
                continue;
            };
            if !chain.active() || !enabled(chain.bones[2]) {
                continue;
            }
            if let Some(previous) = memory.take() {
                for (row, (solved, animated)) in chain
                    .bones
                    .iter()
                    .zip(previous.solved.iter().zip(&previous.animated))
                {
                    if held_solve(staged, *row, solved) {
                        put(staged, *row, animated);
                    }
                }
            }
            let Some(physics) = tick.physics else {
                continue;
            };
            let local = staged.as_deref().unwrap_or(committed);
            let (foot, foot_rotation) = staged_world(local, tick.parents, chain.bones[2]);
            let foot = foot.w_axis.truncate();
            let origin = staged_world(local, tick.parents, ground.character)
                .0
                .w_axis
                .truncate();
            if foot.y - origin.y > ground.lifted_above {
                continue;
            }
            let top = DVec3::new(foot.x, origin.y + ground.reach_up, foot.z);
            let skip = |owner: usize| under(tick.parents, owner, ground.character);
            let Some((distance, normal)) =
                physics.ground_below(top, ground.reach_up + ground.reach_down, &skip)
            else {
                continue;
            };
            let offset = ground.reach_up - distance;
            let weight = weights.get(&chain.id).copied().unwrap_or(chain.weight);
            let weight = f64::from(weight) * (tick.ease)(chain.bones[0]);
            let rotation = chain.match_rotation.then(|| {
                let normal = normal.try_normalize().unwrap_or(DVec3::Y);
                (DQuat::from_rotation_arc(DVec3::Y, normal) * foot_rotation).normalize()
            });
            *goal = Some(Goal {
                position: foot + DVec3::Y * offset,
                rotation,
                drop: (-offset).max(0.0) * weight.clamp(0.0, 1.0),
            });
        }
        // Each hips bone goes down by the larger drop of its feet.
        for ((_, row), held) in self.hips.iter().zip(lowered.iter_mut()) {
            let drop = self
                .chains
                .iter()
                .zip(&goals)
                .filter(|(chain, _)| chain.ground.as_ref().and_then(|g| g.hips) == Some(*row))
                .filter_map(|(_, goal)| goal.map(|goal| goal.drop))
                .fold(0.0_f64, f64::max);
            let animated = staged.as_deref().unwrap_or(committed)[*row].clone();
            let mut solved = animated.clone();
            if drop > 0.0 {
                let local = staged.as_deref().unwrap_or(committed);
                let parent = tick.parents[*row].map_or(DMat4::IDENTITY, |above| {
                    staged_world(local, tick.parents, above).0
                });
                let down = parent.inverse().transform_vector3(DVec3::NEG_Y * drop);
                if down.is_finite() {
                    let moved = DVec3::from_array(animated.translation.map(f64::from)) + down;
                    solved.translation = moved.to_array().map(|value| value as f32);
                    put(staged, *row, &solved);
                }
            }
            *held = Some(Lowered { animated, solved });
        }
        (goals, wrote)
    }

    /// Turn every Look At, then solve every chain, over the staged poses.
    /// `enabled` says whether an object is active.
    pub(crate) fn step(
        &self,
        tick: &PoseTick,
        enabled: impl Fn(usize) -> bool,
        staged: &mut Option<Vec<Transform>>,
    ) -> Staged {
        let (committed, parents) = (tick.committed, tick.parents);
        let weights = tick
            .weights
            .filter(|writes| !writes.is_empty())
            .map(|writes| {
                let mut next = (*self.weights).clone();
                next.extend(
                    writes
                        .iter()
                        .filter(|(id, _)| {
                            self.chains.iter().any(|chain| &chain.id == *id) || self.looks.has(id)
                        })
                        .map(|(id, weight)| (id.clone(), *weight)),
                );
                Arc::new(next)
            });
        let current_weights = weights.as_ref().unwrap_or(&self.weights);
        let looks = (!self.looks.is_empty()).then(|| {
            self.looks.step(
                committed,
                parents,
                current_weights,
                tick.looks,
                tick.dt,
                &enabled,
                tick.ease,
                staged,
            )
        });
        let mut moved = looks.as_ref().is_some_and(|looks| looks.moved);
        let mut memory = self.memory.clone();
        let mut lowered = self.lowered.clone();
        let goals = if self.chains.iter().any(|chain| chain.ground.is_some()) {
            let (goals, wrote) = self.ground_goals(
                tick,
                current_weights,
                &enabled,
                &mut memory,
                &mut lowered,
                staged,
            );
            moved |= wrote;
            goals
        } else {
            Vec::new()
        };
        for (index, (chain, memory)) in self.chains.iter().zip(&mut memory).enumerate() {
            let goal = if chain.ground.is_some() {
                match goals[index] {
                    Some(goal) => (goal.position, goal.rotation),
                    None => continue,
                }
            } else {
                let Some(target) = chain
                    .target
                    .filter(|_| chain.active() && enabled(chain.bones[2]))
                else {
                    continue;
                };
                let local = staged.as_deref().unwrap_or(committed);
                let (matrix, rotation) = staged_world(local, parents, target);
                (
                    matrix.w_axis.truncate(),
                    chain.match_rotation.then_some(rotation),
                )
            };
            let local = staged.as_deref().unwrap_or(committed);
            let mut pose = chain.bones.map(|bone| local[bone].clone());
            // A bone nothing wrote this tick still holds the last solve.
            if let Some(previous) = memory.as_ref() {
                let past = previous.solved.iter().zip(&previous.animated);
                for (bone, (solved, animated)) in pose.iter_mut().zip(past) {
                    if same_transform(bone, solved) {
                        *bone = animated.clone();
                    }
                }
            }
            let animated = pose.clone();
            let parent = parents[chain.bones[0]]
                .map_or((DMat4::IDENTITY, DQuat::IDENTITY), |row| {
                    staged_world(local, parents, row)
                });
            let pole = chain
                .pole
                .map(|pole| staged_world(local, parents, pole).0.w_axis.truncate());
            let weight = current_weights
                .get(&chain.id)
                .copied()
                .unwrap_or(chain.weight);
            let weight = f64::from(weight) * (tick.ease)(chain.bones[0]);
            let plane = chain.sprite.map(|sprite| {
                let (matrix, _) = staged_world(local, parents, sprite);
                (matrix.x_axis.truncate()).cross(matrix.y_axis.truncate())
            });
            solve_locals(&mut pose, parent, goal.0, goal.1, pole, plane, weight);
            for (bone, solved) in chain.bones.iter().zip(&pose) {
                let current = &staged.as_deref().unwrap_or(committed)[*bone];
                if !same_transform(current, solved) {
                    staged.get_or_insert_with(|| committed.to_vec())[*bone] = solved.clone();
                    moved = true;
                }
            }
            *memory = Some(Memory {
                animated,
                solved: pose,
            });
        }
        Staged {
            memory,
            weights,
            lowered,
            looks,
            moved,
        }
    }

    pub(crate) fn commit(&mut self, staged: Staged) {
        self.memory = staged.memory;
        self.lowered = staged.lowered;
        if let Some(weights) = staged.weights {
            self.weights = weights;
        }
        if let Some(looks) = staged.looks {
            self.looks.commit(looks);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn reach(end: DVec3, target: DVec3, pole: Option<DVec3>) -> Reach {
        Reach {
            root: DVec3::ZERO,
            mid: DVec3::new(1.0, 0.0, 0.0),
            end,
            target,
            pole,
        }
    }

    /// Where the end and middle joint land after the turns.
    fn apply(reach: &Reach, turns: Turns) -> (DVec3, DVec3) {
        let mid = reach.root + turns.root * (reach.mid - reach.root);
        let end = mid + turns.root * (turns.mid * (reach.end - reach.mid));
        (mid, end)
    }

    fn lengths_kept(reach: &Reach, mid: DVec3, end: DVec3) {
        let upper = (reach.mid - reach.root).length();
        let lower = (reach.end - reach.mid).length();
        assert!(((mid - reach.root).length() - upper).abs() < 1e-9);
        assert!(((end - mid).length() - lower).abs() < 1e-9);
    }

    #[test]
    fn reaches_a_target_inside_range_exactly() {
        // An arm bent 90 degrees at the elbow, both bones 1 long.
        let bent = DVec3::new(1.0, 1.0, 0.0);
        for target in [
            DVec3::new(1.2, 0.9, 0.3),
            DVec3::new(-0.5, 1.0, 0.8),
            DVec3::new(0.3, -0.2, 0.1),
        ] {
            let reach = reach(bent, target, None);
            let (mid, end) = apply(&reach, solve(&reach));
            assert!((end - target).length() < 1e-9, "{target} -> {end}");
            lengths_kept(&reach, mid, end);
        }
    }

    #[test]
    fn at_and_beyond_range_straightens_toward_the_target_without_stretching() {
        let bent = DVec3::new(1.0, 1.0, 0.0);
        let at = DVec3::new(0.0, 2.0, 0.0);
        let reach_at = reach(bent, at, None);
        let (mid, end) = apply(&reach_at, solve(&reach_at));
        assert!((end - at).length() < 1e-6, "{end}");
        lengths_kept(&reach_at, mid, end);

        let far = DVec3::new(3.0, 4.0, 0.0);
        let reach_far = reach(bent, far, None);
        let (mid, end) = apply(&reach_far, solve(&reach_far));
        lengths_kept(&reach_far, mid, end);
        // Straight, two long, pointing at the target.
        assert!((end - far.normalize() * 2.0).length() < 1e-6, "{end}");
        assert!((mid - far.normalize()).length() < 1e-6, "{mid}");
    }

    #[test]
    fn a_target_too_near_folds_without_flipping_the_bend() {
        // Upper 2 long, lower 1: nothing nearer than 1 is reachable.
        let reach = Reach {
            root: DVec3::ZERO,
            mid: DVec3::new(2.0, 0.0, 0.0),
            end: DVec3::new(2.0, 1.0, 0.0),
            target: DVec3::new(0.2, 0.1, 0.0),
            pole: None,
        };
        let turns = solve(&reach);
        let (mid, end) = apply(&reach, turns);
        lengths_kept(&reach, mid, end);
        assert!(
            (end.length() - 1.0).abs() < 1e-6,
            "folded as far as it goes: {end}"
        );
        // The middle joint turned about the pose's own axis (+Z), not the other way.
        let (axis, _) = turns.mid.to_axis_angle();
        assert!(axis.z.abs() > 0.999, "{axis}");
    }

    #[test]
    fn a_pole_on_either_side_turns_the_middle_joint_toward_it() {
        let bent = DVec3::new(1.0, 1.0, 0.0);
        let target = DVec3::new(1.4, 0.0, 0.0);
        for side in [1.0, -1.0] {
            let pole = DVec3::new(0.7, 0.0, 3.0 * side);
            let reach = reach(bent, target, Some(pole));
            let (mid, end) = apply(&reach, solve(&reach));
            assert!((end - target).length() < 1e-9, "{end}");
            lengths_kept(&reach, mid, end);
            assert!(mid.z * side > 0.6, "elbow toward the pole: {mid}");
            assert!(mid.y.abs() < 1e-9, "{mid}");
        }
    }

    #[test]
    fn without_a_pole_the_bend_stays_in_the_pose_plane() {
        let bent = DVec3::new(1.0, 1.0, 0.0);
        let target = DVec3::new(1.3, 0.4, 0.0);
        let reach = reach(bent, target, None);
        let (mid, end) = apply(&reach, solve(&reach));
        assert!(mid.z.abs() < 1e-9 && end.z.abs() < 1e-9);
        assert!((end - target).length() < 1e-9);
        // The elbow keeps to the side of the root-to-end line it was on.
        let side = |line: DVec3, point: DVec3| line.cross(point).z.signum();
        assert_eq!(side(target, mid), side(bent, reach.mid), "{mid}");
    }

    #[test]
    fn zero_length_and_collinear_bones() {
        // A zero-length bone gives nothing to turn.
        let degenerate = Reach {
            root: DVec3::ZERO,
            mid: DVec3::ZERO,
            end: DVec3::X,
            target: DVec3::Y,
            pole: None,
        };
        assert_eq!(solve(&degenerate), Turns::NONE);
        let degenerate = Reach {
            mid: DVec3::X,
            ..degenerate
        };
        assert_eq!(solve(&degenerate), Turns::NONE);
        // A straight limb still bends to reach a nearer target, and with a
        // pole bends toward it.
        let straight = DVec3::new(2.0, 0.0, 0.0);
        let target = DVec3::new(1.0, 0.0, 0.5);
        for pole in [None, Some(DVec3::new(1.0, 2.0, 0.0))] {
            let reach = reach(straight, target, pole);
            let (mid, end) = apply(&reach, solve(&reach));
            assert!((end - target).length() < 1e-9, "{end}");
            lengths_kept(&reach, mid, end);
            if pole.is_some() {
                assert!(mid.y > 0.5, "{mid}");
            }
        }
        // A target on the root leaves the aim alone.
        let reach = reach(DVec3::new(1.0, 1.0, 0.0), DVec3::ZERO, None);
        let (mid, end) = apply(&reach, solve(&reach));
        lengths_kept(&reach, mid, end);
        assert!(mid.is_finite() && end.is_finite());
    }

    fn arm() -> [Transform; 3] {
        let bone = |translation: [f32; 3], rotation: [f32; 3]| Transform {
            translation,
            rotation,
            scale: [1.0; 3],
        };
        [
            bone([0.0, 1.0, 0.0], [0.0, 0.0, 0.0]),
            bone([1.0, 0.0, 0.0], [0.0, 0.0, FRAC_PI_2 as f32]),
            bone([1.0, 0.0, 0.0], [0.1, 0.2, 0.3]),
        ]
    }

    fn end_of(pose: &[Transform; 3]) -> DVec3 {
        (pose[0].affine_matrix() * pose[1].affine_matrix() * pose[2].affine_matrix())
            .w_axis
            .truncate()
    }

    #[test]
    fn weight_zero_keeps_the_pose_bit_for_bit_and_half_is_halfway() {
        let target = DVec3::new(1.5, 0.5, 0.6);
        let parent = (DMat4::IDENTITY, DQuat::IDENTITY);
        let mut untouched = arm();
        solve_locals(&mut untouched, parent, target, None, None, None, 0.0);
        for (after, before) in untouched.iter().zip(arm().iter()) {
            assert!(same_transform(after, before));
        }

        let mut full = arm();
        solve_locals(&mut full, parent, target, None, None, None, 1.0);
        assert!(
            (end_of(&full) - target).length() < 1e-5,
            "{}",
            end_of(&full)
        );
        let mut half = arm();
        solve_locals(&mut half, parent, target, None, None, None, 0.5);
        for bone in 0..2 {
            let animated = rotation_of(&arm()[bone]);
            let whole = animated.angle_between(rotation_of(&full[bone]));
            let part = animated.angle_between(rotation_of(&half[bone]));
            assert!(whole > 0.05, "bone {bone} moved");
            assert!((part - whole / 2.0).abs() < 1e-5, "{part} vs {whole}");
            let rest = rotation_of(&half[bone]).angle_between(rotation_of(&full[bone]));
            assert!((rest - whole / 2.0).abs() < 1e-5);
        }
        // The end bone keeps its local rotation unless it matches the target.
        assert_eq!(half[2].rotation, arm()[2].rotation);
    }

    #[test]
    fn match_rotation_gives_the_end_the_targets_world_rotation() {
        let target = DVec3::new(1.2, 1.4, 0.2);
        let wanted = DQuat::from_euler(EulerRot::ZYX, 0.4, -0.7, PI / 3.0);
        let parent_rotation = DQuat::from_rotation_y(0.3);
        let parent = (DMat4::from_quat(parent_rotation), parent_rotation);
        let mut pose = arm();
        solve_locals(&mut pose, parent, target, Some(wanted), None, None, 1.0);
        let world =
            parent_rotation * rotation_of(&pose[0]) * rotation_of(&pose[1]) * rotation_of(&pose[2]);
        assert!(world.angle_between(wanted) < 1e-5);
        let end = (parent.0
            * pose[0].affine_matrix()
            * pose[1].affine_matrix()
            * pose[2].affine_matrix())
        .w_axis
        .truncate();
        assert!((end - target).length() < 1e-5, "{end}");
    }

    #[test]
    fn a_flat_limb_stays_in_its_plane_and_the_pole_picks_the_side() {
        let normal = DVec3::new(0.0, 0.6, 0.8);
        let turn = DQuat::from_rotation_arc(DVec3::Z, normal);
        let flat = |x: f64, y: f64| turn * DVec3::new(x, y, 0.0);
        for end in [flat(1.8, 0.4), flat(1.8, -0.4), flat(2.0, 0.0)] {
            for target in [flat(1.1, 0.7), flat(-1.2, -0.5), flat(-1.5, 0.0)] {
                for pole in [None, Some(flat(0.1, 3.0)), Some(flat(0.1, -3.0))] {
                    let reach = Reach {
                        root: DVec3::ZERO,
                        mid: flat(1.0, 0.0),
                        end,
                        // Both may be off the picture.
                        target: target + normal * 0.7,
                        pole: pole.map(|pole| pole - normal),
                    };
                    let turns = solve_flat(&reach, normal);
                    let (mid, landed) = apply(&reach, turns);
                    assert!((landed - target).length() < 1e-9, "{landed} {target}");
                    assert!(mid.dot(normal).abs() < 1e-9);
                    lengths_kept(&reach, mid, landed);
                    // Only about the normal: the picture never shows its back.
                    for turned in [turns.root * normal, turns.mid * normal] {
                        assert!((turned - normal).length() < 1e-9);
                    }
                    let side = |p: DVec3| normal.dot(target.cross(p)).signum();
                    if let Some(pole) = pole {
                        assert_eq!(side(mid), side(pole), "{target} {pole}");
                    }
                }
            }
        }
        // Beyond reach it is straight, and a target on the shoulder folds it.
        let far = Reach {
            root: DVec3::ZERO,
            mid: flat(1.0, 0.0),
            end: flat(1.8, 0.4),
            target: flat(0.0, 9.0),
            pole: None,
        };
        let (_, end) = apply(&far, solve_flat(&far, normal));
        assert!((end.length() - (1.0 + 0.8_f64.hypot(0.4))).abs() < 1e-9);
        let near = Reach {
            target: DVec3::ZERO,
            ..far
        };
        let (_, end) = apply(&near, solve_flat(&near, normal));
        assert!((end.length() - (1.0 - 0.8_f64.hypot(0.4))).abs() < 1e-9);
        assert_eq!(solve_flat(&near, DVec3::ZERO), Turns::NONE);
    }
}
