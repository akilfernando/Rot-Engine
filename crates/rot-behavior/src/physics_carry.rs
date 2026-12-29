//! Contacts across a rebuild for component changes. The rebuilt world finds
//! every touching pair again; scripts hear only of pairs that changed.
use std::collections::{BTreeMap, HashMap};

use rapier3d_f64::geometry::{ColliderHandle, CollisionEvent, CollisionEventFlags};

use super::{ContactDetails, PhysicsState};

/// Pairs that touched before the rebuild, by Collider component ID in
/// order, and whether either is a trigger.
pub(super) type CarriedContacts = BTreeMap<(String, String), bool>;

fn ordered(a: &str, b: &str) -> (String, String) {
    if a <= b {
        (a.to_owned(), b.to_owned())
    } else {
        (b.to_owned(), a.to_owned())
    }
}

impl PhysicsState {
    fn collider_components(&self) -> HashMap<ColliderHandle, &str> {
        self.component_to_collider
            .iter()
            .map(|(id, &handle)| (handle, id.as_str()))
            .collect()
    }

    /// Remember what touched in the world this one was rebuilt from.
    pub(crate) fn carry_contacts(&mut self, previous: &Self) {
        if !self.collect_events {
            return;
        }
        // Rebuilt twice before a step: nothing was found in between.
        let mut carried = previous.carried_contacts.clone();
        let ids = previous.collider_components();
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
        // A pair that lost a Collider ends without an exit, as when its
        // object is destroyed.
        carried.retain(|(a, b), _| {
            self.component_to_collider.contains_key(a) && self.component_to_collider.contains_key(b)
        });
        self.carried_contacts = carried;
    }

    /// The first step after a rebuild: drop the pairs that only started
    /// again and end those that did not.
    pub(super) fn settle_carried_contacts(
        &mut self,
        events: &mut Vec<(CollisionEvent, Option<ContactDetails>)>,
    ) {
        if self.carried_contacts.is_empty() {
            return;
        }
        let mut carried = std::mem::take(&mut self.carried_contacts);
        let ids = self.collider_components();
        events.retain(|(event, _)| {
            let pair = ids
                .get(&event.collider1())
                .zip(ids.get(&event.collider2()))
                .map(|(a, b)| ordered(a, b));
            !(event.started() && pair.is_some_and(|pair| carried.remove(&pair).is_some()))
        });
        events.extend(carried.into_iter().map(|((a, b), trigger)| {
            let flags = if trigger {
                CollisionEventFlags::SENSOR
            } else {
                CollisionEventFlags::empty()
            };
            let (a, b) = (
                self.component_to_collider[&a],
                self.component_to_collider[&b],
            );
            (CollisionEvent::Stopped(a, b, flags), None)
        }));
    }
}
