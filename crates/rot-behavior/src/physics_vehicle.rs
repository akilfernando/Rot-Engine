//! Vehicles: one Rapier `DynamicRayCastVehicleController` per enabled
//! Vehicle, driven by the inputs scripts stage, updated just before each
//! physics step and drawn through its wheel objects after the write-back.
//!
//! Axes: the car's forward is the object's -Z and its up +Y. Each wheel's
//! suspension points down (-Y) and its axle along +X, so Rapier drives the
//! wheels along up × axle = -Z. Rapier's `index_forward_axis` only signs its
//! own `current_vehicle_speed`, which is not used: speed here is the
//! chassis velocity along its -Z.
//!
//! Units: the scene's stiffness and damping are N/m and N·s/m; Rapier's
//! are per kilogram of chassis, so they are divided by the body's mass.
//! Engine and brake forces are shared between the wheels that take them.
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use glam::{DMat4, DQuat, DVec3, EulerRot};
use rapier3d_f64::control::{DynamicRayCastVehicleController, WheelTuning};
use rapier3d_f64::geometry::InteractionGroups;
use rapier3d_f64::math::Vector;
use rapier3d_f64::pipeline::QueryFilter;
use rot_scene::component_scene::{Component, ComponentScene, ObjectHierarchy};
use rot_scene::vehicle::{Engine, Vehicle};
use rot_scene::{RigidBodyType, Transform};

use super::{same_transform, CollisionLayers, Diagnostic, DiagnosticCode, Phase, PhysicsState};
use crate::physics_debug::Wheel as DebugWheel;

/// A wheel's spring pushes with at most this many newtons per kilogram of
/// chassis: three times the car's weight on one wheel.
const MAX_SUSPENSION_ACCELERATION: f64 = 30.0;

/// What a script last asked of a Vehicle. Kept until changed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct VehicleInputs {
    /// -1..1; negative reverses.
    pub(crate) throttle: f32,
    /// 0..1.
    pub(crate) brake: f32,
    /// -1..1; positive turns right.
    pub(crate) steer: f32,
    /// Locks the wheels that do not steer.
    pub(crate) handbrake: bool,
    /// An Engine's gearbox shifts by itself.
    pub(crate) automatic: bool,
}

impl Default for VehicleInputs {
    fn default() -> Self {
        Self {
            throttle: 0.0,
            brake: 0.0,
            steer: 0.0,
            handbrake: false,
            automatic: true,
        }
    }
}

/// A script's writes to one Vehicle this tick.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct VehicleInputWrite {
    pub(crate) throttle: Option<f32>,
    pub(crate) brake: Option<f32>,
    pub(crate) steer: Option<f32>,
    pub(crate) handbrake: Option<bool>,
    pub(crate) automatic: Option<bool>,
    /// A gear the script shifted to: -1 reverse, 0 neutral, 1 first.
    pub(crate) shift: Option<i32>,
}

/// Below this speed, in m/s, automatic shifting may change direction.
const REST_SPEED: f64 = 0.5;
/// Revs per minute for one radian per second.
const RPM_PER_RADIAN: f64 = 60.0 / std::f64::consts::TAU;
/// A handbrake's grip on a wheel, as the most it may slow the whole car in
/// a second: far beyond what the tyre can hold, so the wheel stays locked.
const HANDBRAKE_ACCELERATION: f64 = 1_000.0;

/// An Engine's state in Play: the gear, the revs and a gear change under
/// way.
#[derive(Clone, Debug)]
pub(crate) struct Gearbox {
    pub(crate) engine: Engine,
    /// -1 reverse, 0 neutral, 1 first.
    pub(crate) gear: i32,
    /// Revs per minute, between idle and the maximum.
    pub(crate) rpm: f64,
    /// The driving wheels' mean turn rate in radians per second, as the
    /// last step left them.
    wheel_rate: f64,
    /// Seconds left of the pause after a gear change.
    shifting: f64,
}

impl Gearbox {
    pub(crate) fn new(engine: Engine) -> Self {
        Self {
            rpm: f64::from(engine.idle_rpm),
            engine,
            gear: 1,
            wheel_rate: 0.0,
            shifting: 0.0,
        }
    }

    /// The engine's revs in `gear` at the wheels' current rate, unclamped.
    fn revs_in(&self, gear: i32) -> f64 {
        (self.wheel_rate * self.engine.ratio(gear) * f64::from(self.engine.final_drive)).abs()
            * RPM_PER_RADIAN
    }

    fn follow_wheels(&mut self, wheel_rate: f64) {
        self.wheel_rate = wheel_rate;
        self.rpm = self.revs_in(self.gear).clamp(
            f64::from(self.engine.idle_rpm),
            f64::from(self.engine.max_rpm),
        );
    }

    /// Changes gear and starts the pause. A gear that does not exist is
    /// ignored.
    pub(crate) fn select(&mut self, gear: i32) {
        if gear == self.gear || !(-1..=self.engine.top_gear()).contains(&gear) {
            return;
        }
        self.gear = gear;
        self.shifting = f64::from(self.engine.shift_time);
        self.follow_wheels(self.wheel_rate);
    }

    /// Counts down a gear change, then picks a gear: reverse or first from
    /// rest by the throttle's sign, up at the shift-up revs and down at the
    /// shift-down revs, each only when the new gear lands between the two.
    fn shift_automatically(&mut self, dt: f64, throttle: f32, speed: f64, automatic: bool) {
        if self.shifting > 0.0 {
            self.shifting -= dt;
            if self.shifting > 1e-9 {
                return;
            }
            self.shifting = 0.0;
        }
        if !automatic {
            return;
        }
        let up = f64::from(self.engine.shift_up_rpm);
        let down = f64::from(self.engine.shift_down_rpm);
        let gear = self.gear;
        let next = if throttle < 0.0 && gear >= 0 && speed < REST_SPEED {
            -1
        } else if throttle > 0.0 && gear <= 0 && speed > -REST_SPEED {
            1
        } else if gear >= 1
            && gear < self.engine.top_gear()
            && self.revs_in(gear) >= up
            && self.revs_in(gear + 1) > down
        {
            gear + 1
        } else if gear > 1 && self.revs_in(gear) <= down && self.revs_in(gear - 1) < up {
            gear - 1
        } else {
            gear
        };
        self.select(next);
    }

    /// The torque at the driving wheels in N·m for `throttle`, signed so
    /// positive drives forward, and the brake share from pressing against
    /// the gear. Nothing during a gear change or in neutral.
    pub(crate) fn drive(&self, throttle: f32) -> (f64, f32) {
        let ratio = self.engine.ratio(self.gear);
        if self.shifting > 0.0 || ratio == 0.0 {
            return (0.0, 0.0);
        }
        let demand = f64::from(throttle) * ratio.signum();
        if demand < 0.0 {
            return (0.0, -demand as f32);
        }
        let torque =
            demand * self.engine.torque(self.rpm) * ratio * f64::from(self.engine.final_drive);
        (torque, 0.0)
    }
}

/// One wheel as the last physics step left it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WheelState {
    pub(crate) grounded: bool,
    /// Spring length from the suspension top to the wheel centre, metres.
    pub(crate) length: f64,
    /// Object whose collider the wheel stands on.
    pub(crate) ground: Option<usize>,
    /// Turn about the axle in radians; grows while rolling forward.
    pub(crate) spin: f64,
    /// Steer angle in radians about the car's up; positive turns left.
    pub(crate) steering: f64,
}

#[derive(Clone, Debug)]
struct WheelSlot {
    object: Option<usize>,
    rest_length: f64,
    radius: f64,
    steers: bool,
    drives: bool,
    /// The suspension top in the body's (unscaled) frame.
    connection: DVec3,
    state: WheelState,
}

#[derive(Clone, Debug)]
pub(super) struct VehicleSlot {
    owner_index: usize,
    component_id: String,
    body_slot: usize,
    controller: DynamicRayCastVehicleController,
    wheels: Vec<WheelSlot>,
    engine_per_wheel: f64,
    brake_per_wheel: f64,
    /// The impulse a locked wheel may take per second of step.
    handbrake_per_wheel: f64,
    max_steer: f64,
    inputs: VehicleInputs,
    /// With an Engine: the gear and revs. Without one the driving wheels
    /// share `engine_per_wheel` as before.
    gearbox: Option<Gearbox>,
    groups: InteractionGroups,
}

/// A Vehicle as the scene authors it, gathered while the world is built.
pub(super) struct VehicleAuthoring {
    pub(super) owner_index: usize,
    pub(super) component_id: String,
    pub(super) vehicle: Vehicle,
}

fn vector(value: DVec3) -> Vector {
    Vector::from_array(value.to_array())
}

fn dvec(value: Vector) -> DVec3 {
    DVec3::from_array(value.to_array())
}

/// The scale an object's world matrix carries along its own axes.
fn axis_scale(matrix: &DMat4) -> DVec3 {
    DVec3::new(
        matrix.x_axis.truncate().length(),
        matrix.y_axis.truncate().length(),
        matrix.z_axis.truncate().length(),
    )
}

impl PhysicsState {
    /// One controller per Vehicle whose object has a Dynamic body.
    pub(super) fn build_vehicles(
        &mut self,
        authored: Vec<VehicleAuthoring>,
        scene: &ComponentScene,
        world_matrices: &[DMat4],
        layers: CollisionLayers<'_>,
    ) {
        let ids: HashMap<&str, usize> = scene
            .objects
            .iter()
            .enumerate()
            .map(|(index, object)| (object.id.as_str(), index))
            .collect();
        for item in authored {
            let Some(&Some(body_slot)) = self.owner_to_body.get(item.owner_index) else {
                continue;
            };
            let slot = &self.body_slots[body_slot];
            if slot.body_type != RigidBodyType::Dynamic {
                continue;
            }
            let Some(body) = self.world.bodies.get(slot.handle) else {
                continue;
            };
            let mass = body.mass();
            if !(mass.is_finite() && mass > 0.0) {
                continue;
            }
            let scale = axis_scale(&world_matrices[item.owner_index]);
            let mut controller = DynamicRayCastVehicleController::new(slot.handle);
            controller.index_up_axis = 1;
            controller.index_forward_axis = 2;
            let mut wheels = Vec::with_capacity(item.vehicle.wheels.len());
            for wheel in &item.vehicle.wheels {
                let damping = f64::from(wheel.damping) / mass;
                let rest_length = f64::from(wheel.rest_length);
                let radius = f64::from(wheel.radius);
                let tuning = WheelTuning {
                    suspension_stiffness: f64::from(wheel.stiffness) / mass,
                    suspension_compression: damping,
                    suspension_damping: damping,
                    max_suspension_travel: rest_length,
                    side_friction_stiffness: 1.0,
                    friction_slip: f64::from(wheel.grip),
                    max_suspension_force: mass * MAX_SUSPENSION_ACCELERATION,
                };
                let connection = DVec3::from_array(wheel.position.map(f64::from)) * scale;
                controller.add_wheel(
                    vector(connection),
                    Vector::NEG_Y,
                    Vector::X,
                    rest_length,
                    radius,
                    &tuning,
                );
                wheels.push(WheelSlot {
                    object: wheel.object.as_deref().and_then(|id| ids.get(id).copied()),
                    rest_length,
                    radius,
                    steers: wheel.steers,
                    drives: wheel.drives,
                    connection,
                    state: WheelState {
                        grounded: false,
                        length: rest_length,
                        ground: None,
                        spin: 0.0,
                        steering: 0.0,
                    },
                });
            }
            let driving = wheels.iter().filter(|wheel| wheel.drives).count();
            self.component_to_vehicle
                .insert(item.component_id.clone(), self.vehicles.len());
            self.vehicles.push(VehicleSlot {
                owner_index: item.owner_index,
                component_id: item.component_id,
                body_slot,
                controller,
                engine_per_wheel: f64::from(item.vehicle.max_engine_force) / driving.max(1) as f64,
                brake_per_wheel: f64::from(item.vehicle.max_brake_force)
                    / wheels.len().max(1) as f64,
                handbrake_per_wheel: mass * HANDBRAKE_ACCELERATION,
                max_steer: f64::from(item.vehicle.max_steer_degrees).to_radians(),
                wheels,
                inputs: VehicleInputs::default(),
                gearbox: item.vehicle.engine.map(Gearbox::new),
                groups: super::layer_groups(&scene.objects[item.owner_index], layers),
            });
        }
    }

    /// Wheel rays test the layers the chassis collides with.
    pub(super) fn sync_vehicle_layers(
        &mut self,
        scene: &ComponentScene,
        layers: CollisionLayers<'_>,
    ) {
        for slot in &mut self.vehicles {
            slot.groups = super::layer_groups(&scene.objects[slot.owner_index], layers);
        }
    }

    /// Carry inputs, wheel spin and suspension over a rebuild of the world.
    pub(super) fn adopt_vehicles(&mut self, previous: &Self) {
        for slot in &mut self.vehicles {
            let Some(&index) = previous.component_to_vehicle.get(&slot.component_id) else {
                continue;
            };
            let old = &previous.vehicles[index];
            slot.inputs = old.inputs;
            if let (Some(gearbox), Some(before)) = (&mut slot.gearbox, &old.gearbox) {
                gearbox.gear = before.gear.clamp(-1, gearbox.engine.top_gear());
                gearbox.shifting = before.shifting;
                gearbox.follow_wheels(before.wheel_rate);
            }
            for ((wheel, before), rapier) in slot
                .wheels
                .iter_mut()
                .zip(&old.wheels)
                .zip(slot.controller.wheels_mut())
            {
                wheel.state = before.state;
                wheel.state.length = before.state.length.min(wheel.rest_length);
                rapier.rotation = before.state.spin;
            }
        }
    }

    pub(crate) fn has_vehicles(&self) -> bool {
        !self.vehicles.is_empty()
    }

    /// Applies the inputs scripts staged this tick.
    pub(crate) fn apply_vehicle_inputs(&mut self, writes: &BTreeMap<String, VehicleInputWrite>) {
        for (component_id, write) in writes {
            let Some(&index) = self.component_to_vehicle.get(component_id) else {
                continue;
            };
            let slot = &mut self.vehicles[index];
            let inputs = &mut slot.inputs;
            if let Some(throttle) = write.throttle {
                inputs.throttle = throttle;
            }
            if let Some(brake) = write.brake {
                inputs.brake = brake;
            }
            if let Some(steer) = write.steer {
                inputs.steer = steer;
            }
            if let Some(handbrake) = write.handbrake {
                inputs.handbrake = handbrake;
            }
            if let Some(automatic) = write.automatic {
                inputs.automatic = automatic;
            }
            if let (Some(gear), Some(gearbox)) = (write.shift, &mut slot.gearbox) {
                gearbox.select(gear);
            }
        }
    }

    /// Runs every Vehicle's suspension, engine, brakes and tyre grip for
    /// the coming step. A chassis another game drives is skipped, and so is
    /// a sleeping one with no throttle; any throttle wakes it.
    pub(crate) fn update_vehicles(&mut self, dt: f64) {
        let Self {
            vehicles,
            body_slots,
            world,
            initial_queries,
            collider_to_owner,
            ..
        } = self;
        for slot in vehicles.iter_mut() {
            let body = &body_slots[slot.body_slot];
            if body.driven || body.body_type != RigidBodyType::Dynamic {
                continue;
            }
            let handle = body.handle;
            let inputs = slot.inputs;
            let Some(chassis) = world.bodies.get_mut(handle) else {
                continue;
            };
            let sleeping = chassis.is_sleeping();
            // With an Engine: the gear for this step, the torque it gives
            // and any brake from pressing against the gear.
            let mut brake = inputs.brake;
            let mut torque = None;
            if let Some(gearbox) = &mut slot.gearbox {
                if !sleeping || inputs.throttle != 0.0 {
                    let forward = dvec(chassis.rotation() * Vector::NEG_Z);
                    let speed = forward.dot(dvec(chassis.linvel()));
                    gearbox.shift_automatically(dt, inputs.throttle, speed, inputs.automatic);
                }
                let (drive, against) = gearbox.drive(inputs.throttle);
                brake = brake.max(against);
                torque =
                    Some(drive / slot.wheels.iter().filter(|w| w.drives).count().max(1) as f64);
            }
            let steering = -f64::from(inputs.steer) * slot.max_steer;
            let braking = brake > 0.0;
            for (wheel, rapier) in slot.wheels.iter_mut().zip(slot.controller.wheels_mut()) {
                let locked = inputs.handbrake && !wheel.steers;
                rapier.steering = if wheel.steers { steering } else { 0.0 };
                rapier.engine_force = if !wheel.drives || braking || locked {
                    0.0
                } else if let Some(torque) = torque {
                    torque / wheel.radius
                } else {
                    f64::from(inputs.throttle) * slot.engine_per_wheel
                };
                // Rapier's brake is the most impulse a wheel may take in a step.
                rapier.brake = if locked {
                    slot.handbrake_per_wheel * dt
                } else {
                    f64::from(brake) * slot.brake_per_wheel * dt
                };
                wheel.state.steering = rapier.steering;
            }
            if sleeping {
                if inputs.throttle == 0.0 {
                    continue;
                }
                chassis.wake_up(true);
            }
            // Spin before the update: locked wheels keep it, and the
            // driving wheels' change sets the revs.
            let mut before = [0.0; rot_scene::vehicle::MAX_WHEELS];
            for (spin, rapier) in before.iter_mut().zip(slot.controller.wheels()) {
                *spin = rapier.rotation;
            }
            let filter = QueryFilter::default()
                .exclude_rigid_body(handle)
                .exclude_sensors()
                .groups(slot.groups);
            let broad_phase = initial_queries.as_ref().unwrap_or(&world.broad_phase);
            let queries = broad_phase.as_query_pipeline_mut(
                world.narrow_phase.query_dispatcher(),
                &mut world.bodies,
                &mut world.colliders,
                filter,
            );
            slot.controller.update_vehicle(dt, queries);
            let mut turned = 0.0;
            let mut driving = 0;
            for ((wheel, rapier), spin) in slot
                .wheels
                .iter()
                .zip(slot.controller.wheels_mut())
                .zip(before)
            {
                if inputs.handbrake && !wheel.steers {
                    rapier.rotation = spin;
                }
                if wheel.drives {
                    turned += rapier.rotation - spin;
                    driving += 1;
                }
            }
            if let Some(gearbox) = &mut slot.gearbox {
                gearbox.follow_wheels(if driving == 0 {
                    0.0
                } else {
                    turned / f64::from(driving) / dt
                });
            }
            for (wheel, rapier) in slot.wheels.iter_mut().zip(slot.controller.wheels()) {
                let info = rapier.raycast_info();
                wheel.state = WheelState {
                    grounded: info.is_in_contact,
                    length: info.suspension_length.clamp(0.0, wheel.rest_length),
                    ground: info
                        .ground_object
                        .and_then(|collider| collider_to_owner.get(&collider).copied()),
                    spin: rapier.rotation,
                    steering: rapier.steering,
                };
            }
        }
    }

    fn vehicle(&self, component_id: &str) -> Option<&VehicleSlot> {
        self.component_to_vehicle
            .get(component_id)
            .map(|&index| &self.vehicles[index])
    }

    /// The inputs a Vehicle is running with.
    pub(crate) fn vehicle_inputs(&self, component_id: &str) -> Option<VehicleInputs> {
        self.vehicle(component_id).map(|slot| slot.inputs)
    }

    /// A Vehicle's Engine as the last step left it; `None` without one.
    pub(crate) fn vehicle_gearbox(&self, component_id: &str) -> Option<&Gearbox> {
        self.vehicle(component_id)?.gearbox.as_ref()
    }

    /// Chassis speed along its forward (-Z) in m/s; negative in reverse.
    pub(crate) fn vehicle_speed(&self, component_id: &str) -> Option<f64> {
        let slot = self.vehicle(component_id)?;
        let body = self
            .world
            .bodies
            .get(self.body_slots[slot.body_slot].handle)?;
        let forward = dvec(body.rotation() * Vector::NEG_Z);
        Some(forward.dot(dvec(body.linvel())))
    }

    /// Wheel `index` (from 0): its state and rest length.
    pub(crate) fn vehicle_wheel(
        &self,
        component_id: &str,
        index: usize,
    ) -> Option<(WheelState, f64)> {
        let wheel = self.vehicle(component_id)?.wheels.get(index)?;
        Some((wheel.state, wheel.rest_length))
    }

    /// Poses each wheel object from its authored Transform: raised by the
    /// spring's compression, turned by the steering, spun about the axle.
    /// Runs after the write-back, on the poses this step produced.
    pub(crate) fn pose_wheels(
        &self,
        scene: &ComponentScene,
        world_matrices: &[DMat4],
        committed: &[Transform],
        staged: &mut Option<Vec<Transform>>,
        clone_committed: impl FnOnce(&[Transform]) -> Vec<Transform>,
    ) -> Result<bool, Diagnostic> {
        let mut clone_fn = Some(clone_committed);
        let mut changed = false;
        for slot in &self.vehicles {
            let scale = axis_scale(&world_matrices[slot.owner_index]);
            for wheel in &slot.wheels {
                let Some(object) = wheel.object else { continue };
                let authored = &scene.objects[object].transform;
                let state = wheel.state;
                let rise = (wheel.rest_length - state.length) / scale.y.max(1e-9);
                let turn = DQuat::from_rotation_y(state.steering)
                    * DQuat::from_rotation_x(-state.spin.rem_euclid(std::f64::consts::TAU))
                    * super::super::two_bone_ik::rotation_of(authored);
                let (z, y, x) = turn.normalize().to_euler(EulerRot::ZYX);
                let mut pose = authored.clone();
                pose.translation[1] = (f64::from(authored.translation[1]) + rise) as f32;
                pose.rotation = [x as f32, y as f32, z as f32];
                let current = &staged.as_deref().unwrap_or(committed)[object];
                if same_transform(current, &pose) {
                    continue;
                }
                pose.validate().map_err(|err| {
                    Diagnostic::plain(
                        DiagnosticCode::InvalidOutput,
                        Phase::Commit,
                        &format!("wheel transform out of range: {err}"),
                    )
                })?;
                let target =
                    staged.get_or_insert_with(|| clone_fn.take().expect("clone once")(committed));
                target[object] = pose;
                changed = true;
            }
        }
        Ok(changed)
    }

    /// For the Wheels debug view: each suspension top and where the wheel
    /// meets the ground (or would, fully extended), from the current pose.
    pub(super) fn debug_wheels(&self, scene: &ComponentScene, out: &mut Vec<DebugWheel>) -> bool {
        for slot in &self.vehicles {
            let Some(body) = self
                .world
                .bodies
                .get(self.body_slots[slot.body_slot].handle)
            else {
                continue;
            };
            let object = &scene.objects[slot.owner_index];
            if object.id.len() > super::Snapshot::ID_LIMIT {
                return true;
            }
            let pose = body.position();
            let down = dvec(pose.rotation * Vector::NEG_Y);
            for wheel in &slot.wheels {
                if out.len() == super::Snapshot::CATEGORY_LIMIT {
                    return true;
                }
                let top = dvec(*pose * vector(wheel.connection));
                let bottom = top + down * (wheel.state.length + wheel.radius);
                out.push(DebugWheel {
                    object: object.id.clone(),
                    top: top.to_array(),
                    bottom: bottom.to_array(),
                    grounded: wheel.state.grounded,
                    layer: slot.groups.memberships.bits().trailing_zeros() as u8,
                });
            }
        }
        false
    }
}

/// Wheel objects scripts may not move, with the reason they are told.
pub(crate) fn wheel_protections(
    scene: &ComponentScene,
    hierarchy: &ObjectHierarchy,
) -> Vec<(usize, Cow<'static, str>)> {
    let mut protected = Vec::new();
    for (owner, object) in scene.objects.iter().enumerate() {
        if !hierarchy.effectively_enabled[owner] {
            continue;
        }
        for component in &object.components {
            let Component::Vehicle(vehicle) = &component.kind else {
                continue;
            };
            if !component.enabled {
                continue;
            }
            for wheel in &vehicle.wheels {
                let Some(index) = wheel
                    .object
                    .as_deref()
                    .and_then(|id| scene.objects.iter().position(|item| item.id == id))
                else {
                    continue;
                };
                protected.push((
                    index,
                    Cow::Owned(format!(
                        "the Vehicle {} on {:?} steers, spins and lifts this wheel; \
                         set its throttle, brake and steer instead",
                        component.id, object.id
                    )),
                ));
            }
        }
    }
    protected
}

#[cfg(test)]
impl PhysicsState {
    /// Rapier's turn of each wheel about its axle, for tests.
    pub(crate) fn vehicle_wheel_spins(&self, component_id: &str) -> Vec<f64> {
        self.vehicle(component_id).map_or_else(Vec::new, |slot| {
            slot.controller
                .wheels()
                .iter()
                .map(|wheel| wheel.rotation)
                .collect()
        })
    }

    /// The force each wheel pushed with in the last step, for tests.
    pub(crate) fn vehicle_wheel_forces(&self, component_id: &str) -> Vec<f64> {
        self.vehicle(component_id).map_or_else(Vec::new, |slot| {
            slot.controller
                .wheels()
                .iter()
                .map(|wheel| wheel.engine_force)
                .collect()
        })
    }

    /// Whether the Vehicle's chassis sleeps, for tests.
    pub(crate) fn vehicle_sleeping(&self, component_id: &str) -> bool {
        self.vehicle(component_id).is_some_and(|slot| {
            self.world.bodies[self.body_slots[slot.body_slot].handle].is_sleeping()
        })
    }
}
