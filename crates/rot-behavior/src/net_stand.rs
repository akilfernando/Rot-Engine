//! Poses from other games that this game cannot use.
//!
//! A pose is looked at twice. When it arrives, together with the others of
//! its tick and with every object where the poses so far take it: one that
//! would put something out of the world is left out as if it had been lost,
//! so the object stays where it was and goes on smoothly from there with
//! the next good one. And when the tick puts everything in place, only if
//! that fails: a script, a body or a third game may have moved a parent
//! since. The object then takes the first of three places that stands: the
//! newest pose, where it was, or where the scene has it.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use glam::EulerRot;
use rot_scene::component_scene::ComponentScene;
use rot_scene::Transform;

use crate::net::{NetEvent, NetState};
use crate::net_reach::{place, Below, Locals, Placed};
use crate::predict_net::Place;

use super::{
    mover, net_sync_of, sync_at, NetSyncRuntime, NetSyncTick, NetSyncWrites, Ring, Snapshot,
};

/// How much of a script error the Console shows: it may quote the message.
const MAX_FAULT_CHARS: usize = 400;

/// What a warning is about; it is told once.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum About {
    /// A peer, and the kind of thing it sent.
    Peer(u32, &'static str),
    /// A script of this game, and the event it failed on.
    Script(String, String),
}

/// A warning about what a peer sent.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PeerWarning {
    pub(crate) about: About,
    pub(crate) text: String,
}

impl PeerWarning {
    pub(crate) fn pose(peer: u32, object: &str) -> Self {
        Self {
            about: About::Peer(peer, "pose"),
            text: format!("Left out a pose of peer {peer}: {object} cannot be there"),
        }
    }

    /// An object this game has back, still where another game left it.
    fn put_back(object: &str) -> Self {
        Self {
            about: About::Peer(0, "pose"),
            text: format!("Moved {object} back: it could not stay where another game left it"),
        }
    }

    /// A fault in this game's own script, so it says which and why.
    /// `event` is told once for each script, `name` is what the peer sent.
    pub(crate) fn fault(peer: u32, about: (&str, String), name: &str, why: &str) -> Self {
        let why: String = why.chars().take(MAX_FAULT_CHARS).collect();
        Self {
            about: About::Script(about.0.to_owned(), about.1),
            text: format!("A script failed on {name} from peer {peer}: {why}"),
        }
    }

    pub(crate) fn spawn(peer: u32, asset: &str, why: &str) -> Self {
        Self {
            about: About::Peer(peer, "spawn"),
            text: format!("Left out a spawn of peer {peer}, prefab {asset:?}: {why}"),
        }
    }
}

impl Ring {
    fn newest(&self) -> Option<Place> {
        let newest = self.snapshots.back()?;
        Some(Snapshot::local(newest.translation, newest.rotation))
    }

    fn arrived(&self, now: u64) -> bool {
        self.snapshots.back().is_some_and(|last| last.at == now)
    }

    /// Only `place`, as if the last pose had been that one.
    fn settle_at(&mut self, place: Place, now: u64) {
        let Some(mut last) = self.snapshots.pop_back() else {
            return;
        };
        let (translation, [x, y, z]) = place;
        last.at = now;
        last.translation = glam::DVec3::from_array(translation.map(f64::from));
        last.rotation =
            glam::DQuat::from_euler(EulerRot::ZYX, f64::from(z), f64::from(y), f64::from(x));
        last.velocity = None;
        self.snapshots.clear();
        self.snapshots.push_back(last);
    }
}

impl NetSyncRuntime {
    /// Takes the poses that cannot be used out of `rings`, this tick's.
    /// `local` is where everything is so far this tick. What another game
    /// left somewhere and nobody moves any more makes way for a pose first,
    /// or it could hold its parent for good: those objects are returned with
    /// the place the scene has for them.
    pub(super) fn refuse(
        &self,
        tick: &NetSyncTick<'_>,
        local: &[Transform],
        rings: &mut HashMap<usize, Ring>,
        reset: bool,
    ) -> (Vec<PeerWarning>, Vec<(usize, Place)>) {
        let none = (Vec::new(), Vec::new());
        let mut arrived: Vec<(usize, usize)> = rings
            .iter()
            .filter(|(_, ring)| ring.arrived(tick.now))
            .filter_map(|(&slot, _)| Some((slot, *tick.indices.get(&self.slots[slot].id)?)))
            .collect();
        if arrived.is_empty() {
            return none;
        }
        let below: Rc<Below> = (tick.below)();
        arrived.retain(|&(_, index)| below.matters(index));
        if arrived.is_empty() {
            return none;
        }
        arrived.sort_unstable();
        let owners = below.owners(arrived.iter().map(|&(_, index)| index));
        if owners.is_empty() {
            return none;
        }
        // Every object another game moves counts as where it is going.
        let state = &tick.view.state;
        let mut locals = Locals::new(local);
        for (row, slot) in self.slots.iter().enumerate() {
            let ring = match rings.get(&row) {
                // Added below.
                Some(ring) if ring.arrived(tick.now) => continue,
                Some(ring) => ring,
                None if reset => continue,
                None => &slot.ring,
            };
            let mover = mover(state, sync_at(tick.scene, tick.indices, &slot.id), &slot.id);
            if mover != Some(ring.from) || mover == state.id {
                continue;
            }
            if let (Some(&index), Some(place)) = (tick.indices.get(&slot.id), ring.newest()) {
                locals.put(index, place);
            }
        }
        // An object that is shown takes its place whoever controls it.
        for &(slot, index) in &arrived {
            if let Some(place) = rings[&slot].newest() {
                locals.put(index, place);
            }
        }
        if below.all_stand(&owners, &locals) {
            return none;
        }
        let shown = |object: &str| {
            let mut events = tick.view.events.iter();
            events
                .any(|event| matches!(event, NetEvent::Show(shown) if shown.pose.object == object))
        };
        // Without this tick's pose an object goes on to the one before it.
        let before = |slot: usize| {
            let kept = !reset && !shown(&self.slots[slot].id);
            if kept {
                self.slots[slot].ring.clone()
            } else {
                Ring::default()
            }
        };
        let mut arrived: Vec<(usize, Placed)> = arrived
            .iter()
            .map(|&(slot, index)| {
                let last = before(slot).newest();
                let instead = vec![last.unwrap_or(place(&local[index]))];
                (slot, Placed::new(index, instead))
            })
            .collect();
        // Objects have to do with each other only below the same root.
        let mut left = self.left_behind(tick, local, rings);
        let mut roots = BTreeMap::<usize, (BTreeSet<usize>, Vec<_>, Vec<_>)>::new();
        for owner in owners {
            roots.entry(below.root(owner)).or_default().0.insert(owner);
        }
        for (_, placed) in &mut arrived {
            if let Some((_, here, _)) = roots.get_mut(&below.root(placed.index)) {
                here.push(placed);
            }
        }
        for placed in &mut left {
            if let Some((_, _, left)) = roots.get_mut(&below.root(placed.index)) {
                left.push(placed);
            }
        }
        for (owners, mut here, mut left) in roots.into_values() {
            // What fails whatever is left out is for the tick to find.
            if !below.all_stand(&owners, &locals) {
                below.settle_with(&owners, &mut locals, &mut here, &mut left);
            }
        }
        let mut warnings = Vec::new();
        let mut moved = Vec::new();
        for placed in left.iter().filter(|placed| placed.used > 0) {
            let id = &tick.scene.objects[placed.index].id;
            rings.insert(self.index[id], Ring::default());
            warnings.push(PeerWarning::put_back(id));
            moved.push((placed.index, placed.instead[0]));
        }
        for (slot, placed) in &arrived {
            if placed.used > 0 {
                let id = &self.slots[*slot].id;
                let refused = rings.insert(*slot, before(*slot)).expect("arrived");
                warnings.push(PeerWarning::pose(refused.from, id));
            }
        }
        (warnings, moved)
    }

    /// Objects still where another game had them, which it has not said for
    /// two seconds; an owner that plays on does each second.
    fn left_behind(
        &self,
        tick: &NetSyncTick<'_>,
        local: &[Transform],
        rings: &HashMap<usize, Ring>,
    ) -> Vec<Placed> {
        let long = (2.0 / tick.fixed_dt).round() as u64;
        let slots = self.slots.iter().enumerate();
        let mut left = Vec::new();
        for (_, slot) in slots.filter(|(row, slot)| slot.placed && !rings.contains_key(row)) {
            let (Some((put, at)), Some(&index)) = (slot.put, tick.indices.get(&slot.id)) else {
                continue;
            };
            let heard = slot.ring.snapshots.back().map_or(0, |last| last.at);
            if at.max(heard) + long < tick.now && put == place(&local[index]) {
                let authored = place(&tick.scene.objects[index].transform);
                left.push(Placed::new(index, vec![authored]));
            }
        }
        left
    }

    /// The objects whose places other games had a part in, this session or
    /// before, with what to try for each when the tick cannot use them.
    pub(crate) fn placed(
        &self,
        state: Option<&NetState>,
        writes: Option<&NetSyncWrites>,
        (scene, indices): (&ComponentScene, &HashMap<String, usize>),
        committed: &[Transform],
    ) -> Vec<Placed> {
        let reset = writes.is_some_and(|writes| writes.reset);
        let mut placed = Vec::new();
        for (row, slot) in self.slots.iter().enumerate() {
            let staged = writes.and_then(|writes| {
                let mut rings = writes.rings.iter();
                rings
                    .find(|(staged, _)| *staged == row)
                    .map(|(_, ring)| ring)
            });
            if !slot.placed && staged.is_none() {
                continue;
            }
            let Some(&index) = indices.get(&slot.id) else {
                continue;
            };
            let was = place(&committed[index]);
            let authored = place(&scene.objects[index].transform);
            // Where it is going, if another game still moves it.
            let ring = staged.or((!reset).then_some(&slot.ring));
            let newest = ring.and_then(|ring| {
                let mover = mover(state?, net_sync_of(scene, index), &slot.id);
                let follows = mover == Some(ring.from) && mover != state?.id;
                ring.newest().filter(|_| follows)
            });
            let instead = newest.into_iter().chain([was, authored]).collect();
            placed.push(Placed::new(index, instead));
        }
        placed
    }

    /// Whether another game had a part in where an object is.
    pub(crate) fn was_placed(&self, object: &str) -> bool {
        let slot = self.index.get(object).map(|&slot| &self.slots[slot]);
        slot.is_some_and(|slot| slot.placed)
    }

    /// After the tick could not use where `held` were going: they go on
    /// from where they are. Returns who sent them there.
    pub(crate) fn hold(
        &self,
        state: Option<&NetState>,
        writes: &mut Option<NetSyncWrites>,
        held: &[(String, Place)],
        now: u64,
    ) -> Vec<PeerWarning> {
        let mut warnings = Vec::new();
        for (object, place) in held {
            let Some(&slot) = self.index.get(object) else {
                continue;
            };
            let writes = writes.get_or_insert_with(NetSyncWrites::default);
            let row = match writes.rings.iter().position(|(row, _)| *row == slot) {
                Some(row) => row,
                None => {
                    writes.rings.push((slot, self.slots[slot].ring.clone()));
                    writes.rings.len() - 1
                }
            };
            writes.put.push((slot, (*place, now)));
            let ring = &mut writes.rings[row].1;
            // A step the host decides about leaves no pose here.
            let peer = if ring.snapshots.is_empty() {
                state.and_then(|state| state.owner(object).filter(|_| state.live()))
            } else {
                Some(ring.from)
            };
            ring.settle_at(*place, now);
            let own = state.and_then(|state| state.id);
            warnings.push(match peer.filter(|&peer| Some(peer) != own) {
                Some(peer) => PeerWarning::pose(peer, object),
                None => PeerWarning::put_back(object),
            });
        }
        warnings
    }
}
