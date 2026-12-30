//! Look At in Play: after animation, root motion, scripts, Nav Agents and
//! Net Sync, and before Two Bone IK, each Look At turns its bone (and a
//! share of the turn on the bone's parent) toward its target.
//!
//! The turn is two angles from the animated pose, measured in the bone's
//! animated frame: left-right about the bone's up axis and up-down about its
//! side axis. Each is held within its limit; the pair moves toward the
//! wanted turn by at most the speed times the tick's time. That pair is the
//! only state kept between ticks; it is committed with the tick, read by
//! `host.save.objects` and put back by `host.save.restore`.
//!
//! As with Two Bone IK, a bone nothing wrote this tick still holds the last
//! turned pose; it is put back to the animated pose it was turned from.
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{FRAC_PI_2, PI};
use std::sync::Arc;

use glam::{DMat4, DQuat, DVec3};
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::Transform;

use super::same_transform;
use super::two_bone_ik::{rotation_of, staged_world, with_rotation, Weights};

/// Why a script may not move a turned bone.
pub(crate) const PROTECTED: &str =
    "a Look At turns this Transform after animation; move its target instead";

/// Nearer than this many metres, a target gives no direction: an f32 pose
/// puts a target placed on the bone a little off it.
const EPSILON: f64 = 1e-4;

/// A turn from the animated pose: [left-right, up-down] in radians.
pub(crate) type Aim = [f64; 2];

/// What scripts and saves changed, committed with the tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shared {
    /// Targets scripts set, by component ID: an object ID, or `None` for
    /// none.
    pub(crate) targets: BTreeMap<String, Option<String>>,
    /// The turn each Look At holds, by component ID; missing is no turn.
    pub(crate) aims: BTreeMap<String, Aim>,
}

/// One tick's script or restore change to one Look At.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct LookWrite {
    /// A new target: its object ID and index in this tick's population.
    pub(crate) target: Option<Option<(String, usize)>>,
    /// A saved turn put back.
    pub(crate) aim: Option<Aim>,
}

/// Script and restore changes by component ID.
pub(crate) type Writes = BTreeMap<String, LookWrite>;

/// One Look At component in the running population.
#[derive(Clone, Debug)]
pub(crate) struct Look {
    id: String,
    bone: usize,
    /// The parent that shares the turn, when the share is above 0.
    neck: Option<usize>,
    target: Option<usize>,
    /// A target a script set, resolved in this population.
    script_target: Option<Option<usize>>,
    forward: DVec3,
    up: DVec3,
    weight: f32,
    limits: Aim,
    /// Radians a second.
    speed: f64,
    share: f64,
    enabled: bool,
}

/// A bone's animated pose and the pose a turn wrote over it.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    animated: Transform,
    solved: Transform,
}

#[derive(Clone, Debug, PartialEq)]
struct Memory {
    bone: Held,
    neck: Option<Held>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LookAtRuntime {
    /// In hierarchy order, so a bone below another sees its turn.
    looks: Arc<[Look]>,
    memory: Vec<Option<Memory>>,
    shared: Arc<Shared>,
}

/// One tick's turns, committed with the tick.
pub(crate) struct Staged {
    memory: Vec<Option<Memory>>,
    shared: Option<Arc<Shared>>,
    targets: Option<Vec<Option<Option<usize>>>>,
    pub(crate) moved: bool,
}

/// The turn toward `to`, a direction in the bone's animated frame, within
/// `limits`. A target behind the bone keeps the side `last` turned to, so
/// the turn does not flip between left and right from tick to tick. `None`
/// when `to` has no length.
pub(crate) fn aim(to: DVec3, forward: DVec3, up: DVec3, limits: Aim, last: Aim) -> Option<Aim> {
    let side = up.cross(forward);
    let (ahead, across, above) = (to.dot(forward), to.dot(side), to.dot(up));
    // NaN counts as too near.
    if (ahead * ahead + across * across + above * above).partial_cmp(&(EPSILON * EPSILON))
        != Some(std::cmp::Ordering::Greater)
    {
        return None;
    }
    let mut turn = across.atan2(ahead);
    let tilt = above.atan2(ahead.hypot(across));
    if turn.abs() > FRAC_PI_2 && last[0] != 0.0 && turn.signum() != last[0].signum() {
        turn = last[0].signum() * PI;
    }
    Some([
        turn.clamp(-limits[0], limits[0]),
        tilt.clamp(-limits[1], limits[1]),
    ])
}

/// Move `from` toward `to` by at most `step` radians.
pub(crate) fn approach(from: Aim, to: Aim, step: f64) -> Aim {
    let (left, up) = (to[0] - from[0], to[1] - from[1]);
    let distance = left.hypot(up);
    if distance <= step {
        return to;
    }
    let part = step / distance;
    [from[0] + left * part, from[1] + up * part]
}

/// The turn as a rotation in the bone's own animated frame: left-right
/// about `up`, then up-down toward `up`.
pub(crate) fn turn(aim: Aim, forward: DVec3, up: DVec3) -> DQuat {
    let side = up.cross(forward);
    (DQuat::from_axis_angle(up, aim[0]) * DQuat::from_axis_angle(-side, aim[1])).normalize()
}

fn axis(vector: [f64; 3]) -> DVec3 {
    DVec3::from_array(vector)
}

impl LookAtRuntime {
    pub(crate) fn is_empty(&self) -> bool {
        self.looks.is_empty()
    }

    /// Whether a Look At has this component ID.
    pub(crate) fn has(&self, id: &str) -> bool {
        self.looks.iter().any(|look| look.id == id)
    }

    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Rebuild for a changed population or authored components. Memory,
    /// turns and script targets carry over by component ID.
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
        let mut looks = Vec::new();
        for (owner, object) in scene.objects.iter().enumerate() {
            for component in &object.components {
                let Component::LookAt(look) = &component.kind else {
                    continue;
                };
                let find = |id: &str| indices.get(id).copied();
                let script_target = self
                    .shared
                    .targets
                    .get(&component.id)
                    .map(|id| id.as_deref().and_then(find));
                looks.push(Look {
                    id: component.id.clone(),
                    bone: owner,
                    neck: hierarchy.parents[owner].filter(|_| look.parent_share > 0.0),
                    target: look.target.as_deref().and_then(find),
                    script_target,
                    forward: axis(look.forward_axis.vector()),
                    up: axis(look.forward_axis.up()),
                    weight: look.weight,
                    limits: [
                        f64::from(look.left_right_limit).to_radians(),
                        f64::from(look.up_down_limit).to_radians(),
                    ],
                    speed: f64::from(look.speed).to_radians(),
                    share: f64::from(look.parent_share),
                    enabled: component.enabled,
                });
            }
        }
        looks.sort_by_key(|look| rank[look.neck.unwrap_or(look.bone)]);
        let previous: HashMap<&str, &Option<Memory>> = self
            .looks
            .iter()
            .zip(&self.memory)
            .map(|(look, memory)| (look.id.as_str(), memory))
            .collect();
        self.memory = looks
            .iter()
            .map(|look| {
                previous
                    .get(look.id.as_str())
                    .and_then(|memory| (*memory).clone())
            })
            .collect();
        let gone = |id: &String| !looks.iter().any(|look| &look.id == id);
        if self.shared.targets.keys().any(gone) || self.shared.aims.keys().any(gone) {
            let shared = Arc::make_mut(&mut self.shared);
            shared.targets.retain(|id, _| !gone(id));
            shared.aims.retain(|id, _| !gone(id));
        }
        self.looks = looks.into();
    }

    /// An authored edit in Play replaces the target a script set.
    pub(crate) fn forget_target(&mut self, id: &str) {
        if self.shared.targets.contains_key(id) {
            Arc::make_mut(&mut self.shared).targets.remove(id);
            if let Some(index) = self.looks.iter().position(|look| look.id == id) {
                let mut looks = self.looks.to_vec();
                looks[index].script_target = None;
                self.looks = looks.into();
            }
        }
    }

    /// The bones scripts may not move.
    pub(crate) fn protected(&self) -> impl Iterator<Item = usize> + '_ {
        self.looks
            .iter()
            .filter(|look| look.enabled)
            .flat_map(|look| std::iter::once(look.bone).chain(look.neck))
    }

    /// Tell `each` the turned and the animated pose of `object` in every Look
    /// At that turned it, the last first.
    pub(crate) fn each_turned(&self, object: usize, each: &mut dyn FnMut(&Transform, &Transform)) {
        for (look, memory) in self.looks.iter().zip(&self.memory).rev() {
            let Some(memory) = memory else {
                continue;
            };
            let neck = memory.neck.as_ref().filter(|_| look.neck == Some(object));
            let bone = (look.bone == object).then_some(&memory.bone);
            for held in neck.into_iter().chain(bone) {
                each(&held.solved, &held.animated);
            }
        }
    }

    /// Turn every enabled Look At over the staged poses, moving each turn
    /// by at most its speed times `dt`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn step(
        &self,
        committed: &[Transform],
        parents: &[Option<usize>],
        weights: &Weights,
        writes: Option<&Writes>,
        dt: f64,
        enabled: &dyn Fn(usize) -> bool,
        ease: &dyn Fn(usize) -> f64,
        staged: &mut Option<Vec<Transform>>,
    ) -> Staged {
        let writes = writes.filter(|writes| !writes.is_empty());
        let mut shared = None::<Shared>;
        let mut targets = None::<Vec<Option<Option<usize>>>>;
        if let Some(writes) = writes {
            for (index, look) in self.looks.iter().enumerate() {
                let Some(write) = writes.get(&look.id) else {
                    continue;
                };
                let next = shared.get_or_insert_with(|| (*self.shared).clone());
                if let Some(target) = &write.target {
                    next.targets
                        .insert(look.id.clone(), target.as_ref().map(|(id, _)| id.clone()));
                    targets.get_or_insert_with(|| {
                        self.looks.iter().map(|look| look.script_target).collect()
                    })[index] = Some(target.as_ref().map(|(_, index)| *index));
                }
                if let Some(aim) = write.aim {
                    next.aims.insert(look.id.clone(), aim);
                }
            }
        }
        let mut memory = self.memory.clone();
        let mut moved = false;
        for (index, (look, memory)) in self.looks.iter().zip(&mut memory).enumerate() {
            if !look.enabled || !enabled(look.bone) {
                continue;
            }
            let aims = shared.as_ref().map_or(&self.shared.aims, |next| &next.aims);
            let last = aims.get(&look.id).copied().unwrap_or([0.0, 0.0]);
            let local = staged.as_deref().unwrap_or(committed);
            let mut bone = local[look.bone].clone();
            let mut neck = look.neck.map(|neck| local[neck].clone());
            // A bone nothing wrote this tick still holds the last turn.
            if let Some(previous) = memory.as_ref() {
                if same_transform(&bone, &previous.bone.solved) {
                    bone = previous.bone.animated.clone();
                }
                if let (Some(neck), Some(held)) = (neck.as_mut(), previous.neck.as_ref()) {
                    if same_transform(neck, &held.solved) {
                        *neck = held.animated.clone();
                    }
                }
            }
            let animated = (bone.clone(), neck.clone());
            // The animated world frame of the bone: its parent as staged,
            // with the neck put back to its animated pose, and its own pose.
            let parent = match (look.neck, neck.as_ref()) {
                (Some(row), Some(neck)) => {
                    let (matrix, rotation) = parents[row]
                        .map_or((DMat4::IDENTITY, DQuat::IDENTITY), |above| {
                            staged_world(local, parents, above)
                        });
                    (matrix * neck.affine_matrix(), rotation * rotation_of(neck))
                }
                _ => parents[look.bone].map_or((DMat4::IDENTITY, DQuat::IDENTITY), |row| {
                    staged_world(local, parents, row)
                }),
            };
            let frame = (
                parent.0 * bone.affine_matrix(),
                parent.1 * rotation_of(&bone),
            );
            let target = look.script_target.unwrap_or(look.target);
            let target = targets
                .as_ref()
                .and_then(|targets| targets[index])
                .unwrap_or(target);
            let weight = f64::from(weights.get(&look.id).copied().unwrap_or(look.weight));
            let wanted = match target.filter(|_| weight > 0.0) {
                None => [0.0, 0.0],
                Some(target) => {
                    let point = staged_world(local, parents, target).0.w_axis.truncate();
                    let to = frame.1.inverse() * (point - frame.0.w_axis.truncate());
                    aim(to, look.forward, look.up, look.limits, last)
                        .map_or(last, |full| [full[0] * weight, full[1] * weight])
                }
            };
            let now = approach(last, wanted, look.speed * dt.max(0.0));
            if now != last {
                let next = shared.get_or_insert_with(|| (*self.shared).clone());
                if now == [0.0, 0.0] {
                    next.aims.remove(&look.id);
                } else {
                    next.aims.insert(look.id.clone(), now);
                }
            }
            let shown = ease(look.bone);
            let now = now.map(|angle| angle * shown);
            let (solved_bone, solved_neck) = if now == [0.0, 0.0] {
                animated.clone()
            } else {
                let rotation = rotation_of(&bone);
                let whole = turn(now, look.forward, look.up);
                match neck.as_ref() {
                    None => (with_rotation(&bone, rotation * whole), None),
                    Some(neck_pose) => {
                        let part = turn(
                            [now[0] * look.share, now[1] * look.share],
                            look.forward,
                            look.up,
                        );
                        let neck_rotation = rotation_of(neck_pose);
                        (
                            with_rotation(&bone, rotation * part.inverse() * whole),
                            Some(with_rotation(
                                neck_pose,
                                neck_rotation * rotation * part * rotation.inverse(),
                            )),
                        )
                    }
                }
            };
            let mut write = |row: usize, pose: &Transform| {
                let current = &staged.as_deref().unwrap_or(committed)[row];
                if !same_transform(current, pose) {
                    staged.get_or_insert_with(|| committed.to_vec())[row] = pose.clone();
                    moved = true;
                }
            };
            write(look.bone, &solved_bone);
            if let (Some(row), Some(pose)) = (look.neck, solved_neck.as_ref()) {
                write(row, pose);
            }
            *memory = Some(Memory {
                bone: Held {
                    animated: animated.0,
                    solved: solved_bone,
                },
                neck: animated
                    .1
                    .zip(solved_neck)
                    .map(|(animated, solved)| Held { animated, solved }),
            });
        }
        Staged {
            memory,
            shared: shared.map(Arc::new),
            targets,
            moved,
        }
    }

    pub(crate) fn commit(&mut self, staged: Staged) {
        self.memory = staged.memory;
        if let Some(shared) = staged.shared {
            self.shared = shared;
        }
        if let Some(targets) = staged.targets {
            let mut looks = self.looks.to_vec();
            for (look, target) in looks.iter_mut().zip(targets) {
                look.script_target = target;
            }
            self.looks = looks.into();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIMITS: Aim = [70f64.to_radians(), 40f64.to_radians()];

    #[test]
    fn the_turn_points_the_forward_axis_at_the_target_inside_the_limits() {
        for (forward, up) in [
            (DVec3::Z, DVec3::Y),
            (DVec3::NEG_X, DVec3::Y),
            (DVec3::Y, DVec3::Z),
        ] {
            for to in [
                DVec3::new(0.3, 0.2, 1.0),
                DVec3::new(-0.5, -0.3, 1.0),
                DVec3::new(0.2, 0.4, 0.9),
            ] {
                // The same direction measured in this bone's own axes.
                let frame = DQuat::from_rotation_arc(DVec3::Z, forward);
                let frame = DQuat::from_rotation_arc(frame * DVec3::Y, up) * frame;
                let to = frame * to;
                let aimed = aim(to, forward, up, LIMITS, [0.0; 2]).unwrap();
                let facing = turn(aimed, forward, up) * forward;
                assert!(
                    (facing - to.normalize()).length() < 1e-12,
                    "{forward} {to}: {facing}"
                );
            }
        }
    }

    #[test]
    fn past_the_limits_the_turn_holds_at_the_limit() {
        let far_left = DVec3::new(-3.0, 0.0, 1.0);
        let aimed = aim(far_left, DVec3::Z, DVec3::Y, LIMITS, [0.0; 2]).unwrap();
        assert!((aimed[0] + LIMITS[0]).abs() < 1e-12, "{aimed:?}");
        let high = DVec3::new(0.0, 5.0, 1.0);
        let aimed = aim(high, DVec3::Z, DVec3::Y, LIMITS, [0.0; 2]).unwrap();
        assert!((aimed[1] - LIMITS[1]).abs() < 1e-12, "{aimed:?}");
        assert_eq!(aim(DVec3::ZERO, DVec3::Z, DVec3::Y, LIMITS, [0.0; 2]), None);
    }

    #[test]
    fn a_target_behind_keeps_the_side_it_was_turned_to() {
        // Straight behind, a hair to either side, from a turn to the left.
        let left = [-LIMITS[0], 0.0];
        for across in [1e-6, -1e-6, 0.0] {
            let behind = DVec3::new(across, 0.0, -1.0);
            let aimed = aim(behind, DVec3::Z, DVec3::Y, LIMITS, left).unwrap();
            assert_eq!(aimed[0], -LIMITS[0], "{across}");
        }
        // Back in front on the right, it turns right.
        let front = DVec3::new(1.0, 0.0, 0.5);
        assert!(aim(front, DVec3::Z, DVec3::Y, LIMITS, left).unwrap()[0] > 0.0);
    }

    #[test]
    fn the_turn_moves_no_further_than_the_step() {
        let mut now = [0.0, 0.0];
        let wanted = [1.0, -0.5];
        for _ in 0..12 {
            let next = approach(now, wanted, 0.1);
            let moved = (next[0] - now[0]).hypot(next[1] - now[1]);
            assert!(moved <= 0.1 + 1e-12, "{moved}");
            now = next;
        }
        assert_eq!(now, wanted);
    }
}
