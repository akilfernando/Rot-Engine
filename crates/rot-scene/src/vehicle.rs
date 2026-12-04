//! Vehicle: turns the Dynamic Rigid Body on the same object into a car with
//! up to eight ray-cast wheels. The simulation lives in `rot-behavior`.
//!
//! The car's forward is the object's forward, -Z; its up is +Y. Wheel
//! positions are in the object's own space.
use crate::component_scene::{Component, ObjectNode, RigidBodyType};
use crate::{ColliderRole, SceneError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The most wheels one Vehicle may have.
pub const MAX_WHEELS: usize = 8;
/// Upper bound on lengths, forces and spring rates: a safety limit on
/// untrusted files, far beyond any car.
const LIMIT: f32 = 1.0e9;

/// One wheel: a suspension spring hanging down from `position`, a tyre of
/// `radius` at its end, and what the wheel does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wheel {
    /// A child of the Vehicle's object that shows the wheel. In Play it
    /// rides the suspension, steers and spins.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    /// The top of the suspension, in the object's own space.
    pub position: [f32; 3],
    /// Tyre radius in metres.
    #[serde(skip_serializing_if = "is_default_radius")]
    pub radius: f32,
    /// Spring length at rest, in metres, from `position` down to the
    /// wheel's centre.
    #[serde(skip_serializing_if = "is_default_rest_length")]
    pub rest_length: f32,
    /// Spring rate in newtons per metre.
    #[serde(skip_serializing_if = "is_default_stiffness")]
    pub stiffness: f32,
    /// Damper rate in newton-seconds per metre.
    #[serde(skip_serializing_if = "is_default_damping")]
    pub damping: f32,
    /// How hard the tyre can push before it slides, as a share of the load
    /// on it: 1 is ordinary road grip, 0 is ice.
    #[serde(skip_serializing_if = "is_default_grip")]
    pub grip: f32,
    /// Turns with the steering.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub steers: bool,
    /// Takes engine force.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub drives: bool,
}

pub const DEFAULT_RADIUS: f32 = 0.35;
pub const DEFAULT_REST_LENGTH: f32 = 0.3;
pub const DEFAULT_STIFFNESS: f32 = 35_000.0;
pub const DEFAULT_DAMPING: f32 = 4_500.0;
pub const DEFAULT_GRIP: f32 = 1.5;

fn is_default_radius(value: &f32) -> bool {
    *value == DEFAULT_RADIUS
}
fn is_default_rest_length(value: &f32) -> bool {
    *value == DEFAULT_REST_LENGTH
}
fn is_default_stiffness(value: &f32) -> bool {
    *value == DEFAULT_STIFFNESS
}
fn is_default_damping(value: &f32) -> bool {
    *value == DEFAULT_DAMPING
}
fn is_default_grip(value: &f32) -> bool {
    *value == DEFAULT_GRIP
}

impl Default for Wheel {
    fn default() -> Self {
        Self {
            object: None,
            position: [0.0; 3],
            radius: DEFAULT_RADIUS,
            rest_length: DEFAULT_REST_LENGTH,
            stiffness: DEFAULT_STIFFNESS,
            damping: DEFAULT_DAMPING,
            grip: DEFAULT_GRIP,
            steers: false,
            drives: false,
        }
    }
}

impl Wheel {
    /// A wheel at `position`; front wheels steer and rear wheels drive.
    pub fn at(position: [f32; 3]) -> Self {
        let front = position[2] < 0.0;
        Self {
            position,
            steers: front,
            drives: !front,
            ..Self::default()
        }
    }
}

/// Engine, brakes and steering for the whole car, and its wheels.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Vehicle {
    /// Newtons at full throttle, shared between the driving wheels.
    #[serde(skip_serializing_if = "is_default_engine")]
    pub max_engine_force: f32,
    /// Newtons at full brake, shared between all wheels.
    #[serde(skip_serializing_if = "is_default_brake")]
    pub max_brake_force: f32,
    /// How far the steering wheels turn at full lock, in degrees.
    #[serde(skip_serializing_if = "is_default_steer")]
    pub max_steer_degrees: f32,
    /// 1 to 8 wheels.
    pub wheels: Vec<Wheel>,
}

pub const DEFAULT_ENGINE_FORCE: f32 = 6_000.0;
pub const DEFAULT_BRAKE_FORCE: f32 = 12_000.0;
pub const DEFAULT_STEER_DEGREES: f32 = 30.0;
pub const MAX_STEER_DEGREES: f32 = 89.0;

fn is_default_engine(value: &f32) -> bool {
    *value == DEFAULT_ENGINE_FORCE
}
fn is_default_brake(value: &f32) -> bool {
    *value == DEFAULT_BRAKE_FORCE
}
fn is_default_steer(value: &f32) -> bool {
    *value == DEFAULT_STEER_DEGREES
}

impl Default for Vehicle {
    /// A four-wheeled car about 1.6 m wide with a 2.6 m wheelbase.
    fn default() -> Self {
        Self {
            max_engine_force: DEFAULT_ENGINE_FORCE,
            max_brake_force: DEFAULT_BRAKE_FORCE,
            max_steer_degrees: DEFAULT_STEER_DEGREES,
            wheels: default_wheels(),
        }
    }
}

/// Front left, front right, rear left, rear right.
pub fn default_wheels() -> Vec<Wheel> {
    [
        [-0.8, 0.0, -1.3],
        [0.8, 0.0, -1.3],
        [-0.8, 0.0, 1.3],
        [0.8, 0.0, 1.3],
    ]
    .map(Wheel::at)
    .to_vec()
}

fn invalid(message: String) -> SceneError {
    SceneError::Invalid(message)
}

fn check(
    component_id: &str,
    name: &str,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
) -> Result<(), SceneError> {
    if range.contains(&value) {
        Ok(())
    } else {
        Err(invalid(format!(
            "Vehicle {component_id} {name} must be in {}..={}",
            range.start(),
            range.end()
        )))
    }
}

impl Vehicle {
    /// Ranges and counts that need nothing but the component.
    pub fn validate_settings(&self, component_id: &str) -> Result<(), SceneError> {
        check(
            component_id,
            "max_engine_force",
            self.max_engine_force,
            0.0..=LIMIT,
        )?;
        check(
            component_id,
            "max_brake_force",
            self.max_brake_force,
            0.0..=LIMIT,
        )?;
        check(
            component_id,
            "max_steer_degrees",
            self.max_steer_degrees,
            0.0..=MAX_STEER_DEGREES,
        )?;
        if self.wheels.is_empty() || self.wheels.len() > MAX_WHEELS {
            return Err(invalid(format!(
                "Vehicle {component_id} needs 1 to {MAX_WHEELS} wheels"
            )));
        }
        for (index, wheel) in self.wheels.iter().enumerate() {
            let name = |field: &str| format!("wheel {} {field}", index + 1);
            if !wheel
                .position
                .iter()
                .all(|value| value.is_finite() && value.abs() <= 1.0e4)
            {
                return Err(invalid(format!(
                    "Vehicle {component_id} {} must be finite and within 10000",
                    name("position")
                )));
            }
            check(component_id, &name("radius"), wheel.radius, 0.001..=1.0e3)?;
            check(
                component_id,
                &name("rest_length"),
                wheel.rest_length,
                0.0..=1.0e3,
            )?;
            check(
                component_id,
                &name("stiffness"),
                wheel.stiffness,
                0.001..=LIMIT,
            )?;
            check(component_id, &name("damping"), wheel.damping, 0.0..=LIMIT)?;
            check(component_id, &name("grip"), wheel.grip, 0.0..=1.0e3)?;
            if let Some(id) = &wheel.object {
                crate::validate_id(id)?;
            }
        }
        Ok(())
    }
}

/// One Vehicle per object, beside a Dynamic Rigid Body. Each wheel object
/// is a child of the Vehicle's object, shows one wheel only, and neither it
/// nor anything under it holds a Rigid Body or a blocking collider.
pub(crate) fn validate_vehicle(
    owner: usize,
    objects: &[ObjectNode],
    parents: &[Option<usize>],
    indices: &HashMap<&str, usize>,
) -> Result<(), SceneError> {
    let object = &objects[owner];
    let mut found = None;
    for component in &object.components {
        if let Component::Vehicle(vehicle) = &component.kind {
            if found.is_some() {
                return Err(invalid(format!(
                    "object {} cannot have more than one Vehicle component",
                    object.id
                )));
            }
            found = Some((component, vehicle));
        }
    }
    let Some((component, vehicle)) = found else {
        return Ok(());
    };
    vehicle.validate_settings(&component.id)?;
    let dynamic = object.components.iter().any(|part| {
        matches!(
            part.kind,
            Component::RigidBody {
                body_type: RigidBodyType::Dynamic,
                ..
            }
        )
    });
    if !dynamic {
        return Err(invalid(format!(
            "Vehicle {} needs a Dynamic Rigid Body on its object {}",
            component.id, object.id
        )));
    }
    let mut wheel_rows = Vec::new();
    for (index, wheel) in vehicle.wheels.iter().enumerate() {
        let Some(id) = &wheel.object else { continue };
        let Some(&row) = indices.get(id.as_str()) else {
            return Err(invalid(format!(
                "Vehicle {} wheel {} references missing object {id}",
                component.id,
                index + 1
            )));
        };
        if parents[row] != Some(owner) {
            return Err(invalid(format!(
                "Vehicle {} wheel {} object {id} must be a child of {}",
                component.id,
                index + 1,
                object.id
            )));
        }
        if wheel_rows.contains(&row) {
            return Err(invalid(format!(
                "Vehicle {} shows two wheels on object {id}",
                component.id
            )));
        }
        wheel_rows.push(row);
    }
    if wheel_rows.is_empty() {
        return Ok(());
    }
    // Anything at or under a wheel object would ride with the chassis, not
    // the wheel: no bodies and no blocking colliders there.
    for (row, candidate) in objects.iter().enumerate() {
        let solid = candidate.components.iter().any(|part| {
            matches!(
                part.kind,
                Component::RigidBody { .. }
                    | Component::Collider {
                        role: ColliderRole::Blocker,
                        ..
                    }
            )
        });
        if !solid {
            continue;
        }
        let mut at = Some(row);
        while let Some(current) = at {
            if current == owner {
                break;
            }
            if wheel_rows.contains(&current) {
                return Err(invalid(format!(
                    "Vehicle {} wheel object {} cannot hold a Rigid Body or a blocking \
                     Collider ({} does); the wheels are rays, not colliders",
                    component.id, objects[current].id, candidate.id
                )));
            }
            at = parents[current];
        }
    }
    Ok(())
}

/// The object ids a Vehicle's wheels show, for reference remapping.
pub fn wheel_objects_mut(vehicle: &mut Vehicle) -> impl Iterator<Item = &mut String> {
    vehicle
        .wheels
        .iter_mut()
        .filter_map(|wheel| wheel.object.as_mut())
}

#[cfg(test)]
#[path = "vehicle_tests.rs"]
mod tests;
