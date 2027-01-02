//! Contacts across a rebuild. The rebuilt world finds every touching pair
//! again; scripts hear only of pairs that changed.
use std::collections::{BTreeMap, HashMap};

use rapier3d_f64::geometry::{ColliderHandle, CollisionEvent, CollisionEventFlags};

use super::{CollisionLayers, ComponentScene, ContactDetails, PhysicsState};

/// Pairs that touched before the rebuild, by the IDs of their Collider or
/// Character Controller components in order, and whether either is a trigger.
pub(super) type CarriedContacts = BTreeMap<(String, String), bool>;

fn ordered(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

impl PhysicsState {
    /// The shape of a Collider or Character Controller component.
    pub(super) fn shape_of(&self, component: &str) -> Option<ColliderHandle> {
        self.component_to_collider
            .get(component)
            .copied()
            .or_else(|| {
                let &slot = self.component_to_cc.get(component)?;
                Some(self.cc_slots[slot].collider_handle)
            })
    }

    fn shape_components(&self) -> HashMap<ColliderHandle, &str> {
        let colliders = self.component_to_collider.iter();
        colliders
            .map(|(id, &handle)| (handle, id.as_str()))
            .chain(
                self.cc_slots
                    .iter()
                    .map(|slot| (slot.collider_handle, slot.component_id.as_str())),
            )
            .collect()
    }

    /// Give this world the contacts `previous` found and no script heard of
    /// yet. They name objects by row, and `rows` has the new row of each.
    pub(crate) fn move_pending_events(
        &mut self,
        previous: &Self,
        rows: &[Option<usize>],
        scene: &ComponentScene,
        layers: CollisionLayers<'_>,
    ) {
        let events = previous.pending_events.iter().filter_map(|event| {
            let mut event = *event;
            event.owner_a = rows[event.owner_a]?;
            event.owner_b = rows[event.owner_b]?;
            Some(event)
        });
        self.pending_events = events.collect();
        self.retain_allowed_events(scene, layers);
    }

    /// Remember what touched in the world this one was rebuilt from.
    pub(crate) fn carry_contacts(&mut self, previous: &Self) {
        #[cfg(test)]
        if tests::FORGET.get() {
            return;
        }
        // What a world without listeners found, nobody was told.
        if !self.collect_events || !previous.collect_events {
            return;
        }
        // Rebuilt twice before a step: nothing was found in between.
        let mut carried = previous.carried_contacts.clone();
        let ids = previous.shape_components();
        let phase = &previous.world.narrow_phase;
        let touching = phase
            .contact_pairs()
            .filter(|pair| pair.has_any_active_contact())
            .map(|pair| (pair.collider1, pair.collider2, false))
            .chain(
                phase
                    .intersection_pairs()
                    .filter(|&(_, _, touching)| touching)
                    .map(|(a, b, _)| (a, b, true)),
            );
        for (a, b, trigger) in touching {
            if let (Some(a), Some(b)) = (ids.get(&a), ids.get(&b)) {
                carried.insert(ordered(a, b), trigger);
            }
        }
        // A pair that lost a shape ends without an exit, as when its object
        // is destroyed.
        carried.retain(|(a, b), _| self.shape_of(a).is_some() && self.shape_of(b).is_some());
        self.carried_contacts = carried;
    }

    /// The first step after a rebuild: drop the pairs that only started
    /// again and end those that did not. One that turned between solid and
    /// trigger ends as what it was, then starts as what it is.
    pub(super) fn settle_carried_contacts(
        &mut self,
        events: &mut Vec<(CollisionEvent, Option<ContactDetails>)>,
    ) {
        if self.carried_contacts.is_empty() {
            return;
        }
        let mut carried = std::mem::take(&mut self.carried_contacts);
        let ids = self.shape_components();
        let stop = |(a, b): &(String, String), trigger| {
            let flags = if trigger {
                CollisionEventFlags::SENSOR
            } else {
                CollisionEventFlags::empty()
            };
            let (a, b) = self.shape_of(a).zip(self.shape_of(b))?;
            Some((CollisionEvent::Stopped(a, b, flags), None))
        };
        let found = std::mem::take(events);
        for (event, contact) in found {
            if event.started() {
                let pair = ids
                    .get(&event.collider1())
                    .zip(ids.get(&event.collider2()))
                    .map(|(a, b)| ordered(a, b));
                let before = pair.and_then(|pair| carried.remove_entry(&pair));
                match before {
                    Some((_, trigger)) if trigger == event.sensor() => continue,
                    Some((pair, trigger)) => events.extend(stop(&pair, trigger)),
                    None => {}
                }
            }
            events.push((event, contact));
        }
        events.extend(
            carried
                .iter()
                .filter_map(|(pair, &trigger)| stop(pair, trigger)),
        );
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::BTreeMap;
    use std::time::Instant;

    use rot_scene::RigidBodyType;

    use crate::lua_component_tests::{attach_file_script, empty_component_scene, simple_object};
    use crate::physics::tests::{box_object, rb_component};
    use crate::{Engine, Limits};

    thread_local! {
        /// Rebuild as before contacts were carried over a spawn, to compare.
        pub(super) static FORGET: Cell<bool> = const { Cell::new(false) };
    }

    /// A tick with a spawn among 1,000 resting bodies, each with a script
    /// that hears contacts: as it was, with every contact told again, and as
    /// it is. Prints; asserts nothing about time.
    #[test]
    #[ignore = "explicit measurement; a spawn among 1,000 resting bodies"]
    fn bench_spawn_among_1k_resting_bodies() {
        let run = |name: &str, forget: bool, spawn: bool| {
            FORGET.set(forget);
            let mut scene = empty_component_scene("resting");
            scene.objects.extend([
                simple_object("driver", None),
                box_object("coin", [0.0, -50.0, 0.0], [0.5; 3], None),
                box_object("floor", [0.0, -0.5, 0.0], [100.0, 0.5, 100.0], None),
            ]);
            let act = if spawn {
                "h.spawn(h.find('coin'), {translation={0, 50 + n, 0}, rotation={0, 0, 0}, scale={1, 1, 1}})"
            } else {
                ""
            };
            let script = format!(
                "local n = 0 return {{ on_update = function(_, _, _, h) n = n + 1 if n > 60 then {act} end end }}"
            );
            let none = BTreeMap::new;
            let file = "Assets/Driver.lua";
            attach_file_script(&mut scene, "driver", "d", "d", file, &script, none());
            for index in 0..1_000 {
                let id = format!("crate{index}");
                let at = [(index % 32) as f32 * 2.0, 0.5, (index / 32) as f32 * 2.0];
                let body = rb_component(&format!("{id}-rb"), RigidBodyType::Dynamic);
                scene
                    .objects
                    .push(box_object(&id, at, [0.5; 3], Some(body)));
                let listener =
                    "local heard = 0 return { on_collision_enter = function() heard = heard + 1 end }";
                let (part, file) = (format!("{id}-s"), "Assets/Crate.lua");
                attach_file_script(&mut scene, &id, &part, "crate", file, listener, none());
            }
            let mut engine = Engine::new(Limits::default()).unwrap();
            let mut runtime = engine.reset_component(&scene, 0).unwrap();
            for _ in 0..65 {
                engine.step(&mut runtime).unwrap();
            }
            let mut times: Vec<_> = (0..20)
                .map(|_| {
                    let before = Instant::now();
                    engine.step(&mut runtime).unwrap();
                    before.elapsed().as_secs_f64() * 1e3
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "{name}: median {:.2} ms, worst {:.2} ms a tick",
                times[10], times[19]
            );
            FORGET.set(false);
        };
        run("no spawn", false, false);
        run("a spawn, before", true, true);
        run("a spawn, after", false, true);
    }
}
