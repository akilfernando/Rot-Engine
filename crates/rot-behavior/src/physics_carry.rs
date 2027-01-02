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
