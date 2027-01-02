//! Moving a Character Controller without losing a tick to rounding.
//!
//! Rapier's controller has two faults on plain flat ground. A character
//! stands its skin width away, and a position kept in 32-bit numbers can be a
//! hair nearer than that; the cast then misses what it stands on now and
//! then, and the character sinks by the whole move. And a floor whose normal
//! is a hair shorter than 1 can pass for a slope the character slips on,
//! which takes the whole sideways move away.
use rapier3d_f64::control::{
    CharacterCollision, EffectiveCharacterMovement, KinematicCharacterController,
};
use rapier3d_f64::math::{Pose, Vector};
use rapier3d_f64::parry::bounding_volume::BoundingVolume;
use rapier3d_f64::parry::query::ShapeCastOptions;
use rapier3d_f64::pipeline::QueryPipeline;
use rapier3d_f64::prelude::Capsule;

use super::CharacterLength;

/// How far back a cast starts to be outside the skin of what is ahead.
const HAIR: f64 = 1.0e-4;
/// How much of a direction must go into a surface to count as toward it: the
/// rest is going along it.
const HEAD_ON: f64 = 1.0e-2;
/// The shortest move Rapier's controller makes.
const SHORTEST: f64 = 1.0e-5;

/// How far beyond its skin Rapier's controller looks for what carries it.
const CARRIED_FROM: f64 = 0.05;

/// Whether something that moves by itself is near enough to carry the
/// character. Rapier adds its motion to what is left of a move after each
/// thing met and tells nobody, so what was left no longer says how far the
/// character should have gone, and going a leg again would add it twice.
fn is_carried(
    controller: &KinematicCharacterController,
    queries: &QueryPipeline<'_>,
    capsule: &Capsule,
    at: &Pose,
) -> bool {
    let CharacterLength::Absolute(skin) = controller.offset else {
        return true;
    };
    let near = capsule.aabb(at).loosened(skin + CARRIED_FROM);
    let mut near = queries.intersect_aabb_conservative(near);
    near.any(|(_, collider)| {
        let body = collider.parent().and_then(|body| queries.bodies.get(body));
        body.is_some_and(|body| {
            let still = body.linvel() == Vector::ZERO && body.angvel() == Vector::ZERO;
            body.is_kinematic() && !still
        })
    })
}

/// `controller.move_shape`, with a move that missed what was ahead or lost
/// its way along a flat floor put right.
pub(super) fn sure_footed(
    controller: &KinematicCharacterController,
    dt: f64,
    queries: &QueryPipeline<'_>,
    capsule: &Capsule,
    pose: Pose,
    wanted: Vector,
) -> (EffectiveCharacterMovement, Vec<CharacterCollision>) {
    let go = |from: &Pose, wanted: Vector| {
        let mut collisions = Vec::new();
        let moved = controller.move_shape(dt, queries, capsule, from, wanted, |collision| {
            collisions.push(collision);
        });
        (moved, collisions)
    };
    let (mut moved, mut collisions) = go(&pose, wanted);

    // The last leg of a move met nothing. When something was there already
    // as it began, go that leg again from a hair further back.
    let (begin, leg) = collisions.last().map_or((Vector::ZERO, wanted), |last| {
        let begin = last.translation_applied;
        (begin, moved.translation - begin)
    });
    let length = leg.length();
    let falls = leg.dot(controller.up) < -SHORTEST;
    if let (true, CharacterLength::Absolute(skin)) = (
        length > SHORTEST && (collisions.is_empty() || falls),
        controller.offset,
    ) {
        let toward = leg / length;
        let back = toward * HAIR;
        let from = Pose::from_translation(begin - back) * pose;
        let at_hand = ShapeCastOptions {
            target_distance: skin,
            stop_at_penetration: false,
            // Rounding can put it a little past where the leg began.
            max_time_of_impact: HAIR + HAIR.min(length * 0.5),
            compute_impact_geometry_on_penetration: true,
        };
        let missed = queries.cast_shape(&from, toward, capsule, at_hand);
        // Before the first thing met, nothing was added yet.
        let whole = || {
            let Some(last) = collisions.last() else {
                return true;
            };
            !is_carried(controller, queries, capsule, &last.character_pos)
        };
        if missed.is_some_and(|(_, hit)| toward.dot(hit.normal1) < -HEAD_ON) && whole() {
            let (rest, more) = go(&from, leg + back);
            moved = EffectiveCharacterMovement {
                translation: begin - back + rest.translation,
                ..rest
            };
            // What these tell is counted from where the move began.
            collisions.extend(more.into_iter().map(|mut met| {
                met.translation_applied += begin - back;
                met
            }));
        }
    }

    // After the last thing it met, a character goes on along it. On a flat
    // floor that is all that was left of the sideways move.
    let along = |vector: Vector| vector - controller.up * vector.dot(controller.up);
    if let Some(last) = collisions
        .last()
        .filter(|last| last.hit.normal1.dot(controller.up) > 1.0 - 1.0e-9)
    {
        let left = along(last.translation_remaining);
        let went = along(moved.translation - last.translation_applied);
        if left.length() > SHORTEST
            && went.length() < left.length() * 1.0e-3
            && !is_carried(controller, queries, capsule, &last.character_pos)
        {
            let from = Pose::from_translation(moved.translation) * pose;
            let (rest, more) = go(&from, left);
            let begin = moved.translation;
            moved.translation += rest.translation;
            moved.grounded = rest.grounded;
            moved.is_sliding_down_slope |= rest.is_sliding_down_slope;
            collisions.extend(more.into_iter().map(|mut met| {
                met.translation_applied += begin;
                met
            }));
        }
    }
    (moved, collisions)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
    use crate::physics::tests::box_object;
    use crate::{Engine, Limits};

    const SKIN: f64 = 0.015;

    /// Walks over the seam of two floor boxes from `x`, pressed down at
    /// `down` and going at `along` units a second, against a wall when
    /// `walled`. Returns each tick's place after it landed.
    fn walk(x: f32, down: f64, along: f64, walled: bool) -> Vec<[f64; 3]> {
        let mut scene = empty_component_scene("seam");
        let mut hero = simple_object("hero", None);
        hero.transform.translation = [x, 0.05, 0.0];
        hero.components.push(
            serde_json::from_value(json!({"id": "hero-cc", "enabled": true,
                "type": "character_controller", "radius": 0.3, "height": 1.6,
                "offset": [0, 0.8, 0], "slope_limit_degrees": 45, "step_height": 0.2,
                "skin_width": SKIN, "snap_to_ground": 0.2}))
            .unwrap(),
        );
        scene.objects.extend([
            box_object("left", [0.0, -0.5, 0.0], [20.0, 0.5, 20.0], None),
            box_object("right", [40.0, -0.5, 0.0], [20.0, 0.5, 20.0], None),
            hero,
        ]);
        let side = if walled {
            let wall = box_object("wall", [20.0, 1.0, 1.5], [40.0, 3.0, 0.5], None);
            scene.objects.push(wall);
            1.0
        } else {
            0.0
        };
        let script = format!(
            "return {{ on_update = function(_, _, dt, h)
  h.self:component('CharacterController'):move({{ {along} * dt, -{down} * dt, {side} * dt }})
end }}"
        );
        let (file, none) = ("Assets/Walk.lua", BTreeMap::new());
        attach_file_script(&mut scene, "hero", "walk", "walk", file, &script, none);
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut places = Vec::new();
        for tick in 0..90 {
            engine.step(&mut runtime).unwrap();
            if tick > 10 {
                places.push(runtime.object_world_position("hero").unwrap());
            }
        }
        places
    }

    /// Each start leaves other rounding behind; before, most of them sank or
    /// stood still for a tick somewhere on the way.
    #[test]
    fn a_character_pressed_on_a_flat_floor_neither_sinks_nor_stops() {
        for start in 0..20 {
            let x = 19.0 - start as f32 * 0.013;
            for (down, along) in [(4.0, 2.0), (1.0, 8.0)] {
                let places = walk(x, down, along, false);
                for (tick, pair) in places.windows(2).enumerate() {
                    let what = format!("from {x} at {down} down, {along} along, tick {tick}");
                    let went = pair[1][0] - pair[0][0];
                    assert!(went > along / 60.0 * 0.95, "{what}: went {went}");
                    assert!(pair[1][1] > SKIN - 1.0e-3, "{what}: {:?}", pair[1]);
                }
                assert!(places.last().unwrap()[0] > 20.5, "past the seam");
            }
        }
    }

    #[test]
    fn a_character_rubbing_along_a_wall_sinks_into_neither() {
        for start in 0..12 {
            let x = 19.0 - start as f32 * 0.013;
            for place in walk(x, 1.0, 8.0, true) {
                assert!(place[1] > SKIN - 1.0e-3, "from {x}: {place:?}");
                assert!(place[2] < 0.7 - SKIN + 1.0e-3, "from {x}: {place:?}");
            }
        }
    }

    /// Walks on a Kinematic platform that moves at `ride`, beside a still
    /// floor whose top is level with it and whose edge is at z `floor`.
    /// Returns how far character and platform went in each tick.
    fn ride(z: f32, floor: f32, ride: [f64; 2], along: f64) -> Vec<([f64; 3], [f64; 3])> {
        use crate::physics::tests::rb_component;
        use rot_scene::RigidBodyType;
        let mut scene = empty_component_scene("ride");
        let mut hero = simple_object("hero", None);
        hero.transform.translation = [0.0, 0.03, z];
        hero.components.push(
            serde_json::from_value(json!({"id": "hero-cc", "enabled": true,
                "type": "character_controller", "radius": 0.3, "height": 1.6,
                "offset": [0, 0.8, 0], "slope_limit_degrees": 45, "step_height": 0.2,
                "skin_width": SKIN, "snap_to_ground": 0.2}))
            .unwrap(),
        );
        let body = rb_component("lift-rb", RigidBodyType::Kinematic);
        scene.objects.extend([
            box_object("lift", [0.0, -0.5, 0.0], [30.0, 0.5, 2.0], Some(body)),
            box_object("floor", [0.0, -0.5, floor + 5.0], [30.0, 0.5, 5.0], None),
            hero,
        ]);
        let [x, y] = ride;
        let lift = format!(
            "return {{ on_update = function(o, _, dt)
  o.translation[1] = o.translation[1] + {x} * dt
  o.translation[2] = o.translation[2] + {y} * dt
end }}"
        );
        let walk = format!(
            "return {{ on_update = function(_, _, dt, h)
  h.self:component('CharacterController'):move({{ {along} * dt, -4 * dt, 0 }})
end }}"
        );
        for (object, text) in [("lift", lift), ("hero", walk)] {
            let (file, none) = (format!("Assets/{object}.lua"), BTreeMap::new());
            attach_file_script(&mut scene, object, object, object, &file, &text, none);
        }
        let mut engine = Engine::new(Limits::default()).unwrap();
        let mut runtime = engine.reset_component(&scene, 0).unwrap();
        let mut went = Vec::new();
        for tick in 0..120 {
            let place = |runtime: &crate::Runtime, id| runtime.object_world_position(id).unwrap();
            let (hero, lift) = (place(&runtime, "hero"), place(&runtime, "lift"));
            engine.step(&mut runtime).unwrap();
            if tick > 10 {
                let (to, lift_to) = (place(&runtime, "hero"), place(&runtime, "lift"));
                let gone = |a: [f64; 3], b: [f64; 3]| [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                went.push((gone(hero, to), gone(lift, lift_to)));
            }
        }
        went
    }

    /// Walking back as fast as the platform goes is standing still, also
    /// with a foot on the still floor beside it.
    #[test]
    fn walking_against_a_platform_at_its_speed_stands_still() {
        let far = [(0.0, 20.0), (1.9, 2.0), (2.1, 2.0)].map(|(z, floor)| {
            let went = ride(z, floor, [2.0, 0.0], -2.0);
            went.iter().map(|(hero, _)| hero[0]).sum::<f64>()
        });
        // Rapier loses the walk in a few ticks and then rides along; thrown
        // back, the character goes 2 or more.
        assert!(far.iter().all(|far| far.abs() < 0.5), "went {far:?}");
    }

    /// No tick gives the platform's motion twice.
    #[test]
    fn a_lift_that_goes_down_and_sideways_carries_once() {
        for (down, along) in [(-0.5, 0.0), (-0.5, 2.0), (-1.0, 8.0), (-2.0, 3.0)] {
            for start in 0..6 {
                let speed = 2.0 + f64::from(start) * 0.07;
                let went = ride(0.0, 20.0, [speed, down], along);
                for (tick, (hero, lift)) in went.iter().enumerate() {
                    let most = along / 60.0 + lift[0] + 2.0e-3;
                    assert!(
                        hero[0] < most,
                        "lift {speed} {down}, walk {along}, tick {tick}: {hero:?} past {most}"
                    );
                }
            }
        }
    }
}
