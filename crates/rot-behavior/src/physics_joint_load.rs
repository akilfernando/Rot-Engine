//! How hard each joint pulled over one physics step.
//!
//! Rapier reports a joint's impulse for its last solver substep only, in rows
//! it has made orthogonal, so a blow that lands in an earlier substep never
//! shows there. The whole step does show in what the bodies did: every change
//! of velocity that gravity, forces and contacts do not account for came
//! through the joints. This splits that change among the joints, which gives
//! one answer however many substeps the solver took.
use std::collections::HashMap;

use rapier3d_f64::dynamics::{JointAxesMask, RigidBodyHandle, RigidBodyMassProps};
use rapier3d_f64::geometry::PairContacts;
use rapier3d_f64::math::{Pose, Vector};

use super::{ImpulseJointHandle, PhysicsState};

/// Rounds of conjugate gradients. One joint is exact after one, a chain needs
/// about one a joint, and a steady load starts from the last answer.
const ROUNDS: usize = 64;
/// Stop once what is left to explain is this small a share of the whole.
const SETTLED: f64 = 1.0e-5;
/// How much of the last answer the next step starts from. Bodies in a straight
/// line between two fixed ends can hide a tension that moves none of them; this
/// lets an old one fade instead of staying for good.
const KEPT: f64 = 0.98;

/// A joint whose load is worked out, because it or one it hangs with can
/// break.
#[derive(Clone, Debug)]
pub(super) struct LoadedJoint {
    pub(super) handle: ImpulseJointHandle,
    /// Pulls along the line between its anchors only.
    pub(super) spring: bool,
    /// What it carried last step: a force and a twist about the anchor, each
    /// times seconds. The next step starts looking from here.
    pub(super) carried: (Vector, Vector),
}

/// A body before the step.
pub(super) struct Before {
    handle: RigidBodyHandle,
    pose: Pose,
    linear: Vector,
    angular: Vector,
}

/// One direction a joint holds: a push along `linear` or a twist about
/// `angular`.
struct Row {
    linear: Vector,
    angular: Vector,
}

/// One body's velocities in the balance.
#[derive(Clone, Copy, Default)]
struct Moved {
    linear: Vector,
    angular: Vector,
}

/// A joint and the bodies at its ends, as indices into the balance; `None`
/// for one that nothing moves.
struct Held {
    ends: [Option<usize>; 2],
    /// From each body's centre of mass to the joint.
    arms: [Vector; 2],
    rows: Vec<Row>,
    /// How the joint alone answers a push along each of its rows.
    alone: [[f64; 6]; 6],
}

/// One number for each row of a joint.
type Along = [f64; 6];

impl Held {
    /// The push and twist of `amounts` along the rows.
    fn total(&self, amounts: &Along) -> (Vector, Vector) {
        let (mut push, mut twist) = (Vector::ZERO, Vector::ZERO);
        for (row, amount) in self.rows.iter().zip(amounts) {
            push += row.linear * *amount;
            twist += row.angular * *amount;
        }
        (push, twist)
    }

    fn turn(&self, side: usize, row: &Row) -> Vector {
        self.arms[side].cross(row.linear) + row.angular
    }

    /// How fast the two ends part along each row.
    fn parting(&self, moved: &[Moved]) -> Along {
        let mut parting = [0.0; 6];
        for (side, sign) in [(0, 1.0), (1, -1.0)] {
            let Some(body) = self.ends[side] else {
                continue;
            };
            for (row, value) in self.rows.iter().zip(&mut parting) {
                *value += sign
                    * (row.linear.dot(moved[body].linear)
                        + self.turn(side, row).dot(moved[body].angular));
            }
        }
        parting
    }

    /// Add what `amounts` along the rows does to both bodies.
    fn act(&self, amounts: &Along, masses: &[&RigidBodyMassProps], moved: &mut [Moved]) {
        let (push, twist) = self.total(amounts);
        for (side, sign) in [(0, 1.0), (1, -1.0)] {
            let Some(body) = self.ends[side] else {
                continue;
            };
            let mass = masses[body];
            moved[body].linear += push * mass.effective_inv_mass * sign;
            moved[body].angular +=
                mass.effective_world_inv_inertia * ((self.arms[side].cross(push) + twist) * sign);
        }
    }
}

fn dot(a: &[Along], b: &[Along]) -> f64 {
    a.iter()
        .flatten()
        .zip(b.iter().flatten())
        .map(|(a, b)| a * b)
        .sum()
}

/// Directions one joint cannot move or turn in, in world space, and where it
/// holds. `None` once its bodies are gone.
fn rows(state: &PhysicsState, joint: &LoadedJoint) -> Option<(Vector, Vec<Row>)> {
    let data = state.world.impulse_joints.get(joint.handle)?;
    let body1 = state.world.bodies.get(data.body1())?;
    let body2 = state.world.bodies.get(data.body2())?;
    let frame1 = *body1.position() * data.data.local_frame1;
    let frame2 = *body2.position() * data.data.local_frame2;
    // Where the solver applies the joint's push to both bodies.
    let at = frame2.translation;
    let push = |linear| Row {
        linear,
        angular: Vector::ZERO,
    };
    if joint.spring {
        let along = frame2.translation - frame1.translation;
        let length = along.length();
        return Some((
            at,
            (length > 1.0e-9)
                .then(|| push(along / length))
                .into_iter()
                .collect(),
        ));
    }
    let held = data.data.locked_axes | data.data.limit_axes | data.data.motor_axes;
    let axes = [Vector::X, Vector::Y, Vector::Z].map(|axis| frame1.rotation * axis);
    let mut rows = Vec::with_capacity(6);
    for (mask, axis) in [
        JointAxesMask::LIN_X,
        JointAxesMask::LIN_Y,
        JointAxesMask::LIN_Z,
    ]
    .into_iter()
    .zip(axes)
    {
        if held.contains(mask) {
            rows.push(push(axis));
        }
    }
    for (mask, axis) in [
        JointAxesMask::ANG_X,
        JointAxesMask::ANG_Y,
        JointAxesMask::ANG_Z,
    ]
    .into_iter()
    .zip(axes)
    {
        if held.contains(mask) {
            rows.push(Row {
                linear: Vector::ZERO,
                angular: axis,
            });
        }
    }
    Some((at, rows))
}

/// Solve a small symmetric system in place, leaving directions nothing can
/// move in at zero.
fn solve(matrix: &mut [[f64; 6]; 6], right: &mut [f64; 6], size: usize) {
    let largest = (0..size).fold(0.0_f64, |most, row| most.max(matrix[row][row]));
    let mut used = [false; 6];
    for column in 0..size {
        if matrix[column][column] <= largest * 1.0e-10 {
            continue;
        }
        used[column] = true;
        let pivot = matrix[column];
        let value = right[column];
        for row in column + 1..size {
            let scale = matrix[row][column] / pivot[column];
            for (cell, above) in matrix[row][column..size].iter_mut().zip(&pivot[column..]) {
                *cell -= scale * above;
            }
            right[row] -= scale * value;
        }
    }
    for column in (0..size).rev() {
        if !used[column] {
            right[column] = 0.0;
            continue;
        }
        let known: f64 = (column + 1..size)
            .map(|next| matrix[column][next] * right[next])
            .sum();
        right[column] = (right[column] - known) / matrix[column][column];
    }
}

impl PhysicsState {
    /// The velocities to compare with after the step, of each moving body the
    /// `joints` hold.
    pub(super) fn joint_bodies_before(&self, joints: &[(usize, LoadedJoint)]) -> Vec<Before> {
        let mut bodies = Vec::with_capacity(joints.len() * 2);
        let mut seen = std::collections::HashSet::with_capacity(joints.len() * 2);
        for (_, joint) in joints {
            let Some(data) = self.world.impulse_joints.get(joint.handle) else {
                continue;
            };
            for handle in [data.body1(), data.body2()] {
                let Some(body) = self.world.bodies.get(handle) else {
                    continue;
                };
                if body.is_dynamic() && seen.insert(handle) {
                    bodies.push(Before {
                        handle,
                        pose: *body.position(),
                        linear: body.linvel(),
                        angular: body.angvel(),
                    });
                }
            }
        }
        bodies
    }

    /// The change of velocity over the step just taken that only joints can
    /// explain. Bodies asleep are left out: nothing is measured on them.
    fn unexplained(&self, before: &[Before], dt: f64) -> HashMap<RigidBodyHandle, Moved> {
        let substeps = self
            .world
            .integration_parameters
            .num_solver_iterations
            .max(1) as f64;
        let mut left = HashMap::with_capacity(before.len());
        for Before {
            handle,
            linear,
            angular,
            ..
        } in before
        {
            let Some(body) = self.world.bodies.get(*handle) else {
                continue;
            };
            if body.is_sleeping() {
                continue;
            }
            let mass = body.mass_properties();
            // Rapier damps once, after the solver.
            let solved = body.linvel() * (1.0 + dt * body.linear_damping());
            let turned = body.angvel() * (1.0 + dt * body.angular_damping());
            let mut push = body.user_force() * dt;
            let mut twist = body.user_torque() * dt;
            for &collider in body.colliders() {
                for pair in self.world.narrow_phase.contact_pairs_with(collider) {
                    let PairContacts::Rigid(rigid) = &pair.contacts else {
                        continue;
                    };
                    for manifold in rigid.solver_manifolds() {
                        let data = &manifold.data;
                        if data.solver_contacts.is_empty() {
                            continue;
                        }
                        let first = data.rigid_body1 == Some(*handle);
                        let sign = if first { -1.0 } else { 1.0 };
                        let mut rubbed = false;
                        for point in &manifold.points {
                            let contact = &point.data;
                            let arm = if first {
                                contact.solver_dp1
                            } else {
                                contact.solver_dp2
                            };
                            let mut impulse = data.normal * (contact.impulse * sign);
                            // One friction impulse serves the whole face, and
                            // only its last substep is known.
                            let friction = contact.warmstart_tangent_world;
                            if !rubbed && friction != Vector::ZERO {
                                rubbed = true;
                                impulse -= friction * (sign * substeps);
                            }
                            push += impulse;
                            twist += arm.cross(impulse);
                        }
                    }
                }
            }
            let gravity = self.world.gravity * (body.gravity_scale() * dt);
            let held = mass.effective_inv_mass;
            // A locked axis takes no gravity either.
            let free = Vector::new(
                f64::from(u8::from(held.x > 0.0)),
                f64::from(u8::from(held.y > 0.0)),
                f64::from(u8::from(held.z > 0.0)),
            );
            left.insert(
                *handle,
                Moved {
                    linear: solved - *linear - gravity * free - push * held,
                    angular: turned - *angular - mass.effective_world_inv_inertia * twist,
                },
            );
        }
        left
    }

    /// Update what each joint carried over the step just taken.
    pub(super) fn measure_joint_loads(
        &self,
        joints: &mut [(usize, LoadedJoint)],
        before: &[Before],
        dt: f64,
    ) {
        if dt <= 0.0 {
            return;
        }
        let unexplained = self.unexplained(before, dt);
        let mut indices = HashMap::with_capacity(before.len());
        let mut masses = Vec::with_capacity(before.len());
        let mut left = Vec::with_capacity(before.len());
        for body in before {
            if let Some(moved) = unexplained.get(&body.handle) {
                indices.insert(body.handle, (left.len(), body.pose));
                masses.push(self.world.bodies[body.handle].mass_properties());
                left.push(*moved);
            }
        }
        // The joints to work out, by their place in `joints`. The rest are
        // asleep, and go on carrying what they did.
        let held: Vec<(usize, Held)> = joints
            .iter()
            .enumerate()
            .filter_map(|(index, (_, joint))| Some((index, self.hold(joint, &indices, &masses)?)))
            .collect();
        // Start from last step's answer, along what is held now.
        let mut whole = 0.0;
        let mut given = vec![Moved::default(); left.len()];
        for (index, held) in &held {
            let carried = &mut joints[*index].1.carried;
            let mut amounts = [0.0; 6];
            for (row, amount) in held.rows.iter().zip(&mut amounts) {
                *amount = KEPT * (row.linear.dot(carried.0) + row.angular.dot(carried.1));
            }
            *carried = held.total(&amounts);
            held.act(&amounts, &masses, &mut given);
            whole += dot(&[amounts], &[held.parting(&given)]).abs();
        }
        for (left, given) in left.iter_mut().zip(&given) {
            left.linear -= given.linear;
            left.angular -= given.angular;
        }
        // Conjugate gradients on the joints' own balance, each joint alone as
        // the first guess.
        let guess = |parting: &[Along]| -> Vec<Along> {
            held.iter()
                .zip(parting)
                .map(|((_, held), parting)| {
                    let mut amounts = *parting;
                    solve(&mut { held.alone }, &mut amounts, held.rows.len());
                    amounts
                })
                .collect()
        };
        let mut parting: Vec<Along> = held.iter().map(|(_, held)| held.parting(&left)).collect();
        let mut toward = guess(&parting);
        let mut open = dot(&parting, &toward);
        whole += open;
        for _ in 0..ROUNDS {
            if open <= SETTLED * SETTLED * whole || open <= f64::MIN_POSITIVE {
                break;
            }
            let mut moved = vec![Moved::default(); left.len()];
            for ((_, held), amounts) in held.iter().zip(&toward) {
                held.act(amounts, &masses, &mut moved);
            }
            let answer: Vec<Along> = held.iter().map(|(_, held)| held.parting(&moved)).collect();
            let work = dot(&toward, &answer);
            if work <= f64::MIN_POSITIVE {
                break;
            }
            let step = open / work;
            for ((index, held), amounts) in held.iter().zip(&toward) {
                let (push, twist) = held.total(amounts);
                let carried = &mut joints[*index].1.carried;
                carried.0 += push * step;
                carried.1 += twist * step;
            }
            for (parting, answer) in parting.iter_mut().zip(&answer) {
                for (value, answer) in parting.iter_mut().zip(answer) {
                    *value -= step * answer;
                }
            }
            let next = guess(&parting);
            let still = dot(&parting, &next);
            let keep = still / open;
            open = still;
            for (toward, next) in toward.iter_mut().zip(&next) {
                for (value, next) in toward.iter_mut().zip(next) {
                    *value = next + keep * *value;
                }
            }
        }
    }

    /// Where and how `joint` holds, or `None` when neither body moves.
    fn hold(
        &self,
        joint: &LoadedJoint,
        indices: &HashMap<RigidBodyHandle, (usize, Pose)>,
        masses: &[&RigidBodyMassProps],
    ) -> Option<Held> {
        let (at, rows) = rows(self, joint)?;
        let data = self.world.impulse_joints.get(joint.handle)?;
        let bodies = [data.body1(), data.body2()];
        let ends = bodies.map(|body| indices.get(&body).map(|(index, _)| *index));
        if ends == [None, None] {
            return None;
        }
        // A spinning body's anchor moves round it within the step: take the
        // place half way through.
        let arms = bodies.map(|handle| {
            let body = &self.world.bodies[handle];
            let now = at - body.center_of_mass();
            let Some((_, start)) = indices.get(&handle) else {
                return now;
            };
            (now + start.rotation * (body.position().rotation.inverse() * now)) * 0.5
        });
        let mut held = Held {
            ends,
            arms,
            rows,
            alone: [[0.0; 6]; 6],
        };
        for (side, body) in ends.into_iter().enumerate() {
            let Some(body) = body else { continue };
            let mass = masses[body];
            for (a, row) in held.rows.iter().enumerate() {
                let moved = row.linear * mass.effective_inv_mass;
                let spun = mass.effective_world_inv_inertia * held.turn(side, row);
                for (b, other) in held.rows.iter().enumerate() {
                    held.alone[a][b] += other.linear.dot(moved) + held.turn(side, other).dot(spun);
                }
            }
        }
        Some(held)
    }
}
