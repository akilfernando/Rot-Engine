//! Net Sync on Dynamic bodies. A Dynamic body that another game controls is
//! *driven*: Rapier simulates it as kinematic position-based, it follows the
//! poses Net Sync stages, and it is not written back. Things here still
//! collide with it and are pushed by it. When control arrives here it turns
//! Dynamic again in place, with the controller's last velocity.
//!
//! The scene's Rigid Body is never changed; only the Rapier body's type.
use glam::{DMat4, DQuat};
use rapier3d_f64::dynamics::RigidBodyType as SimulatedType;
use rapier3d_f64::math::{Pose, Rotation, Vector};
use rot_scene::RigidBodyType;

use super::PhysicsState;
use crate::net::MAX_SYNC_VELOCITY;

/// A body's linear and angular velocity.
pub(crate) type BodyVelocity = ([f32; 3], [f32; 3]);

fn vector(value: [f32; 3]) -> Vector {
    Vector::new(
        f64::from(value[0]),
        f64::from(value[1]),
        f64::from(value[2]),
    )
}

impl PhysicsState {
    /// Whether any body is driven by another game.
    pub(crate) fn has_driven(&self) -> bool {
        self.driven_count > 0
    }

    /// Whether the Rigid Body component `component_id` is driven.
    pub(crate) fn is_driven(&self, component_id: &str) -> bool {
        self.component_to_body
            .get(component_id)
            .is_some_and(|&slot| self.body_slots[slot].driven)
    }

    /// Makes the Dynamic body on object `owner` driven or simulated. A
    /// body released to simulation takes `velocity` when given and keeps the
    /// velocity of the motion it followed otherwise. Other bodies are left
    /// alone. Returns whether the body changed.
    pub(crate) fn set_driven(
        &mut self,
        owner: usize,
        driven: bool,
        velocity: Option<BodyVelocity>,
    ) -> bool {
        let Some(&Some(slot_idx)) = self.owner_to_body.get(owner) else {
            return false;
        };
        let slot = &mut self.body_slots[slot_idx];
        if slot.body_type != RigidBodyType::Dynamic || slot.driven == driven {
            return false;
        }
        let Some(body) = self.world.bodies.get_mut(slot.handle) else {
            return false;
        };
        slot.driven = driven;
        if driven {
            self.driven_count += 1;
            body.set_body_type(SimulatedType::KinematicPositionBased, true);
            // Hold still until a pose arrives.
            let pose = *body.position();
            body.set_next_kinematic_position(pose);
        } else {
            self.driven_count -= 1;
            body.set_body_type(SimulatedType::Dynamic, true);
            if let Some((linear, angular)) = velocity {
                let axes = body.locked_axes();
                body.set_linvel(
                    super::super::physics_lock::mask_linear(axes, vector(linear)),
                    true,
                );
                body.set_angvel(
                    super::super::physics_lock::mask_angular(axes, vector(angular)),
                    true,
                );
            }
        }
        true
    }

    /// Every driven body back to simulation, keeping its velocity: the
    /// session ended.
    pub(crate) fn release_driven(&mut self) {
        if self.driven_count == 0 {
            return;
        }
        let owners: Vec<usize> = self
            .body_slots
            .iter()
            .filter(|slot| slot.driven)
            .map(|slot| slot.owner_index)
            .collect();
        for owner in owners {
            self.set_driven(owner, false, None);
        }
    }

    /// Puts the bodies on `owners` back to where their objects are, at rest.
    pub(crate) fn halt(&mut self, owners: &[usize], matrices: &[DMat4], rotations: &[DQuat]) {
        for slot in &self.body_slots {
            if !owners.contains(&slot.owner_index) {
                continue;
            }
            let Some(body) = self.world.bodies.get_mut(slot.handle) else {
                continue;
            };
            let place = matrices[slot.owner_index].w_axis;
            let turn = rotations[slot.owner_index].normalize();
            body.set_position(
                Pose::from_parts(
                    Vector::new(place.x, place.y, place.z),
                    Rotation::from_xyzw(turn.x, turn.y, turn.z, turn.w),
                ),
                true,
            );
            body.set_linvel(Vector::ZERO, true);
            body.set_angvel(Vector::ZERO, true);
        }
    }

    /// After a rebuild: bodies driven before are driven again.
    pub(super) fn adopt_driven(&mut self, previous: &Self) {
        if previous.driven_count == 0 {
            return;
        }
        let owners: Vec<usize> = self
            .body_slots
            .iter()
            .filter(|slot| previous.is_driven(&slot.component_id))
            .map(|slot| slot.owner_index)
            .collect();
        for owner in owners {
            self.set_driven(owner, true, None);
        }
    }

    /// The velocity of the simulated Dynamic body on object `owner`, for a
    /// `Sync`; `None` for any other body or none.
    pub(crate) fn simulated_velocity(&self, owner: usize) -> Option<BodyVelocity> {
        let slot = &self.body_slots[(*self.owner_to_body.get(owner)?)?];
        if slot.body_type != RigidBodyType::Dynamic || slot.driven {
            return None;
        }
        // Other games end the session over a faster one, which a body that
        // another game's hits can have here.
        let within = |velocity: [f32; 3]| {
            velocity.map(|value| value.clamp(-MAX_SYNC_VELOCITY, MAX_SYNC_VELOCITY))
        };
        let (linear, angular) = self.component_velocities(&slot.component_id)?;
        Some((within(linear), within(angular)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use glam::{DMat4, DVec3};
    use rot_scene::RigidBodyType;

    use super::super::tests::{base_scene, box_object, rb_component};
    use super::super::PhysicsState;
    use crate::{Engine, Limits};

    /// A driven body, moved the way a received pose moves it.
    struct Driven {
        physics: PhysicsState,
        world: crate::component_runtime::ComponentWorld,
    }

    impl Driven {
        fn new() -> Self {
            let mut scene = base_scene();
            scene.objects.push(box_object(
                "floor",
                [0.0, -0.5, 0.0],
                [20.0, 0.5, 20.0],
                Some(rb_component("floor-rb", RigidBodyType::Static)),
            ));
            scene.objects.push(box_object(
                "ball",
                [-3.0, 0.5, 0.0],
                [0.5, 0.5, 0.5],
                Some(rb_component("ball-rb", RigidBodyType::Dynamic)),
            ));
            scene.objects.push(box_object(
                "crate",
                [0.0, 0.5, 0.0],
                [0.5, 0.5, 0.5],
                Some(rb_component("crate-rb", RigidBodyType::Dynamic)),
            ));
            let mut engine = Engine::new(Limits::default()).unwrap();
            let runtime = engine.reset_component(&scene, 0).unwrap();
            let world = runtime.component_world.clone().unwrap();
            let physics = world.physics.as_ref().unwrap().borrow().clone();
            Self { physics, world }
        }

        fn index(&self, id: &str) -> usize {
            self.world.object_indices[id]
        }

        /// Moves `id` to `at` through the commit path, as a staged pose does.
        fn place(&mut self, id: &str, at: [f64; 3]) {
            let index = self.index(id);
            let mut matrices = self.world.world_matrices.as_ref().clone();
            matrices[index] = DMat4::from_translation(DVec3::from_array(at));
            let mut local = self.world.local_transforms.as_ref().clone();
            local[index].translation = at.map(|value| value as f32);
            self.world.world_matrices = Arc::new(matrices);
            self.world.local_transforms = Arc::new(local);
            self.physics
                .sync_modified_owners(
                    &self.world.scene,
                    &self.world.hierarchy,
                    &self.world.local_transforms,
                    &self.world.world_matrices,
                    &self.world.world_rotations,
                    &self.world.colliders,
                    &Default::default(),
                    &[index],
                )
                .unwrap();
        }

        fn translation(&self, id: &str) -> [f64; 3] {
            let slot = self.physics.owner_to_body[self.index(id)].unwrap();
            let body = &self.physics.world.bodies[self.physics.body_slots[slot].handle];
            let at = body.translation();
            [at.x, at.y, at.z]
        }

        /// Steps and reports whether write-back moved `id`.
        fn step(&mut self) -> Vec<String> {
            self.physics.step(1.0 / 60.0);
            let mut staged = None;
            self.physics
                .write_back_transforms(
                    &self.world.hierarchy,
                    &self.world.world_matrices,
                    &self.world.world_rotations,
                    &self.world.local_transforms,
                    &mut staged,
                    |committed| committed.to_vec(),
                    None,
                )
                .unwrap();
            let Some(staged) = staged else {
                return Vec::new();
            };
            self.world
                .scene
                .objects
                .iter()
                .enumerate()
                .filter(|(index, _)| {
                    staged[*index].translation != self.world.local_transforms[*index].translation
                })
                .map(|(_, object)| object.id.clone())
                .collect()
        }
    }

    #[test]
    fn a_driven_body_follows_its_poses_pushes_local_bodies_and_returns_to_dynamic() {
        let mut game = Driven::new();
        let ball = game.index("ball");
        let floor = game.index("floor");
        // Only Dynamic bodies are driven.
        assert!(!game.physics.set_driven(floor, true, None));
        assert!(game.physics.set_driven(ball, true, None));
        assert!(!game.physics.set_driven(ball, true, None));
        assert!(game.physics.is_driven("ball-rb") && game.physics.has_driven());
        assert_eq!(game.physics.simulated_velocity(ball), None);

        // Lifted clear of the floor, it hangs where it is put: no gravity.
        game.place("ball", [-3.0, 2.0, 0.0]);
        for _ in 0..30 {
            let moved = game.step();
            assert!(!moved.contains(&"ball".to_owned()), "never written back");
        }
        let held = game.translation("ball");
        assert!((held[1] - 2.0).abs() < 1e-9, "{held:?}");

        // It follows each pose and pushes the crate in its way.
        let mut x = -3.0;
        for _ in 0..60 {
            x += 0.05;
            game.place("ball", [x, 0.5, 0.0]);
            game.step();
            let at = game.translation("ball");
            assert!((at[0] - x).abs() < 1e-9, "{at:?} {x}");
        }
        let pushed = game.translation("crate");
        assert!(pushed[0] > 0.4, "the crate was pushed: {pushed:?}");

        // A Lua write to a driven body is dropped and reported.
        let writes = [(
            "ball-rb".to_owned(),
            crate::physics::RigidBodyWrite {
                velocity: Some([0.0, 50.0, 0.0]),
                ..Default::default()
            },
        )]
        .into();
        assert_eq!(game.physics.apply_lua_writes(&writes), [ball]);

        // Released with a velocity, it is simulated again and moves with it.
        game.place("ball", [-5.0, 3.0, 0.0]);
        game.step();
        assert!(game
            .physics
            .set_driven(ball, false, Some(([4.0, 0.0, 0.0], [0.0; 3]))));
        assert!(!game.physics.has_driven());
        assert_eq!(
            game.physics.simulated_velocity(ball),
            Some(([4.0, 0.0, 0.0], [0.0; 3]))
        );
        let before = game.translation("ball");
        for _ in 0..6 {
            assert!(game.step().contains(&"ball".to_owned()));
        }
        let after = game.translation("ball");
        assert!(
            ((after[0] - before[0]) - 4.0 * 0.1).abs() < 1e-6,
            "{before:?} {after:?}"
        );
        assert!(after[1] < before[1], "gravity acts again: {after:?}");
    }

    /// Other games end the session over a velocity past the limit, so none
    /// is sent, and a body that left the world is put back at rest.
    #[test]
    fn a_body_faster_than_the_limit_is_sent_at_it_and_halts_where_it_was() {
        let mut game = Driven::new();
        let ball = game.index("ball");
        let slot = game.physics.owner_to_body[ball].unwrap();
        let handle = game.physics.body_slots[slot].handle;
        let fast = super::Vector::new(-2.0, 3.0e6, 0.0);
        game.physics.world.bodies[handle].set_linvel(fast, true);
        let (linear, angular) = game.physics.simulated_velocity(ball).unwrap();
        assert_eq!((linear, angular), ([-2.0, 10_000.0, 0.0], [0.0; 3]));

        game.physics.step(1.0 / 60.0);
        let mut lost = Vec::new();
        let world = &game.world;
        let moved = game.physics.write_back_transforms(
            &world.hierarchy,
            &world.world_matrices,
            &world.world_rotations,
            &world.local_transforms,
            &mut None,
            |committed| committed.to_vec(),
            Some(&mut lost),
        );
        assert!(moved.is_ok());
        assert_eq!(lost, [ball]);
        game.physics
            .halt(&lost, &world.world_matrices, &world.world_rotations);
        assert_eq!(game.translation("ball"), [-3.0, 0.5, 0.0]);
        let still = Some(([0.0; 3], [0.0; 3]));
        assert_eq!(game.physics.simulated_velocity(ball), still);
    }

    #[test]
    fn a_rebuild_keeps_driven_bodies_driven() {
        let mut game = Driven::new();
        let ball = game.index("ball");
        game.physics.set_driven(ball, true, None);
        let world = &game.world;
        let rebuilt = PhysicsState::rebuild_preserving_velocities(
            Some(&game.physics),
            &world.scene,
            &world.hierarchy,
            &world.local_transforms,
            &world.world_matrices,
            &world.world_rotations,
            &world.colliders,
            &Default::default(),
            1.0 / 60.0,
            false,
            super::super::CollisionLayers {
                settings: &Default::default(),
                overrides: None,
            },
        )
        .unwrap()
        .unwrap();
        assert!(rebuilt.is_driven("ball-rb") && !rebuilt.is_driven("crate-rb"));
        game.physics = rebuilt;
        game.place("ball", [-3.0, 2.0, 0.0]);
        for _ in 0..10 {
            game.step();
        }
        assert!((game.translation("ball")[1] - 2.0).abs() < 1e-9);
        game.physics.release_driven();
        assert!(!game.physics.has_driven());
    }
}
