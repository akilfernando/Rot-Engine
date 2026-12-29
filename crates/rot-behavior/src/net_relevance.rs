//! Net Sync's **Send To**: which games the host sends an object to, and
//! hiding it in the others.
//!
//! After a tick commits, the host decides for each other game and each Net
//! Sync object. The game that controls an object always has it;
//! `host.net.set_visible` comes next; then the object's Send To. Near
//! measures from the nearest enabled object the other game controls, and a
//! game that controls nothing gets everything. An object is let go a tenth
//! past its distance, so one at the edge does not flicker, and distances are
//! looked at [`NEAR_CHECKS`] times a second. Whatever an object a game has
//! hangs from is sent too, and what hangs from an object it has not got is
//! not.
//!
//! A game that is not sent an object hides it: the object is switched off
//! like `Object:set_enabled(false)`, so everything under it stops drawing,
//! colliding, running scripts and posing. What scripts there say about its
//! own enabled flag is kept apart, in the slot, and applies when it comes
//! back. A [`Shown`] then brings its pose and Animator as they are by then.
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{DMat4, DVec3};
use rot_scene::component_scene::ComponentScene;
use rot_scene::net_sync::SendTo;
use rot_scene::Transform;

use crate::animator::{ResolvedAnimatorMode, ResolvedComponentAnimation, RuntimeAnimatorState};
use crate::net::{
    parse_net_object_id, NetCommand, NetEvent, NetState, NetStatus, NetView, Shown, SyncPose,
    HOST_PEER,
};
use crate::physics::BodyVelocity;

use super::anim::{machines, AnimFull};
use super::{mover, net_sync_of, rotation_quat, sync_at, NetSyncRuntime, Ring, Snapshot};

/// How often Near distances are measured again, a second.
const NEAR_CHECKS: f64 = 5.0;
/// How far past its distance an object is still sent to a game that has it.
const NEAR_MARGIN: f64 = 1.1;

/// What this game hides this tick, by object index as the tick began.
#[derive(Debug, Default)]
pub(crate) struct NetHidden {
    /// The enabled flag scripts set, of objects hidden as the tick began.
    pub(crate) before: BTreeMap<usize, bool>,
    /// The same for objects hidden once it commits. Scripts change it here.
    pub(crate) after: BTreeMap<usize, bool>,
    /// Switches for objects hidden, or shown again, by this tick.
    switches: Vec<(usize, bool)>,
}

impl NetHidden {
    /// Moves what a Timeline staged for hidden objects aside and stages this
    /// tick's hiding and showing. Returns whether anything was staged.
    pub(crate) fn stage(&mut self, enabled: &mut BTreeMap<usize, bool>) -> bool {
        for (index, own) in &mut self.after {
            if let Some(on) = enabled.remove(index) {
                *own = on;
            }
        }
        for &(index, on) in &self.switches {
            enabled.entry(index).or_insert(on);
        }
        !self.switches.is_empty()
    }

    /// Whether `index`, or an object it hangs from, is hidden from now on.
    pub(crate) fn covers(&self, mut index: usize, parents: &[Option<usize>]) -> bool {
        loop {
            if self.after.contains_key(&index) {
                return true;
            }
            match parents[index] {
                Some(parent) => index = parent,
                None => return false,
            }
        }
    }
}

/// What the host reads once a tick has committed.
pub(crate) struct RelevanceTick<'a> {
    pub(crate) state: &'a NetState,
    pub(crate) now: u64,
    pub(crate) fixed_dt: f64,
    pub(crate) scene: &'a ComponentScene,
    pub(crate) indices: &'a HashMap<String, usize>,
    pub(crate) parents: &'a [Option<usize>],
    pub(crate) enabled: &'a [bool],
    pub(crate) committed: &'a [Transform],
    pub(crate) world: &'a [DMat4],
    pub(crate) animations: &'a [ResolvedComponentAnimation],
    pub(crate) animator_states: &'a [RuntimeAnimatorState],
}

/// How an object comes to be sent to a game, weakest first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Why {
    /// Owner Only and not this game's, or left out by a script.
    Never,
    /// Near, and too far away.
    Far,
    /// Sent as long as what it hangs from is: Everyone, or Near to a game
    /// that controls nothing.
    Open,
    /// Near enough, or always sent: a Near object it hangs from is sent too.
    Wanted,
    /// The game controls it.
    Controls,
}

fn limited(scene: &ComponentScene, index: usize) -> bool {
    net_sync_of(scene, index).is_some_and(|sync| sync.send_to != SendTo::Everyone)
}

impl NetSyncRuntime {
    /// Before scripts run: what this tick's events hide and show here.
    /// `None` when nothing is or was hidden, as in every game but a client
    /// that is not sent some object.
    pub(crate) fn hidden(
        &self,
        state: &NetState,
        scene: &ComponentScene,
        indices: &HashMap<String, usize>,
    ) -> Option<NetHidden> {
        let connected = state.status == NetStatus::Connected;
        if !connected && !self.slots.iter().any(|slot| slot.hidden.is_some()) {
            return None;
        }
        let mut hidden = NetHidden::default();
        for slot in &self.slots {
            let Some(&index) = indices.get(&slot.id) else {
                continue;
            };
            let hides = connected && state.hides(&slot.id, limited(scene, index));
            if let Some(own) = slot.hidden {
                hidden.before.insert(index, own);
                if !hides {
                    hidden.switches.push((index, own));
                }
            }
            if hides {
                let own = slot.hidden.unwrap_or(scene.objects[index].enabled);
                hidden.after.insert(index, own);
                if slot.hidden.is_none() {
                    hidden.switches.push((index, false));
                }
            }
        }
        (!hidden.before.is_empty() || !hidden.after.is_empty()).then_some(hidden)
    }

    /// Whether an object just spawned by another game starts hidden here.
    pub(crate) fn starts_hidden(
        state: &NetState,
        root: &rot_scene::component_scene::ObjectNode,
    ) -> bool {
        let limited = root.components.iter().any(|component| {
            matches!(&component.kind, rot_scene::component_scene::Component::NetSync(sync)
                if component.enabled && sync.send_to != SendTo::Everyone)
        });
        state.hides(&root.id, limited)
    }

    /// A committed tick: the objects hidden from now on, each with the
    /// enabled flag its scripts gave it.
    pub(crate) fn commit_hidden(&mut self, hidden: &[(String, bool)]) {
        for slot in &mut self.slots {
            slot.hidden = None;
        }
        for (object, own) in hidden {
            if let Some(&slot) = self.index.get(object) {
                self.slots[slot].hidden = Some(*own);
            }
        }
    }

    /// The enabled flag scripts gave an object that is hidden here.
    pub(crate) fn hidden_enabled(&self, object: &str) -> Option<bool> {
        self.slots[*self.index.get(object)?].hidden
    }

    /// Each object hidden here with the enabled flag its scripts gave it.
    pub(crate) fn hidden_objects(&self) -> impl Iterator<Item = (&str, bool)> {
        self.slots
            .iter()
            .filter_map(|slot| Some((slot.id.as_str(), slot.hidden?)))
    }

    /// Sets the enabled flag of an object that is hidden here, which applies
    /// when it comes back. False when it is not hidden.
    pub(crate) fn set_hidden_enabled(&mut self, object: &str, enabled: bool) -> bool {
        let Some(&slot) = self.index.get(object) else {
            return false;
        };
        let hidden = &mut self.slots[slot].hidden;
        if hidden.is_some() {
            *hidden = Some(enabled);
        }
        hidden.is_some()
    }

    /// After a tick commits: takes over what arrived for objects the same
    /// tick created, which had no slot when its events were read.
    pub(crate) fn arrive(
        &mut self,
        view: &NetView,
        now: u64,
        scene: &ComponentScene,
        indices: &HashMap<String, usize>,
    ) {
        let state = &view.state;
        let mover = |id: &str| mover(state, sync_at(scene, indices, id), id);
        let spawned = |object: &str| {
            view.spawns.iter().any(|action| {
                matches!(action, crate::net::SpawnAction::Spawn { object: made, .. } if made == object)
            })
        };
        if view.spawns.is_empty() {
            return;
        }
        for event in view.events.iter() {
            match event {
                NetEvent::Sync {
                    from,
                    tick,
                    objects,
                } if Some(*from) != state.id => {
                    for pose in objects.iter().filter(|pose| spawned(&pose.object)) {
                        if mover(&pose.object) != Some(*from) {
                            continue;
                        }
                        if let Some(&slot) = self.index.get(&pose.object) {
                            let slot = &mut self.slots[slot];
                            slot.placed = true;
                            slot.ring.push(*from, Snapshot::of(pose, now, *tick));
                        }
                    }
                }
                NetEvent::Anim {
                    from,
                    tick,
                    objects,
                } if Some(*from) != state.id => {
                    for pose in objects.iter().filter(|pose| spawned(&pose.object)) {
                        if state.owner(&pose.object) != Some(*from) {
                            continue;
                        }
                        if let Some(&slot) = self.index.get(&pose.object) {
                            self.slots[slot].anim.receive(*from, now, *tick, pose);
                        }
                    }
                }
                NetEvent::Show(shown) if spawned(&shown.pose.object) => {
                    if let Some(&slot) = self.index.get(&shown.pose.object) {
                        let slot = &mut self.slots[slot];
                        slot.placed = true;
                        slot.ring = Ring::shown(shown, now);
                        if let Some((tick, anim)) = &shown.anim {
                            // Long due, so it is taken over next tick.
                            slot.anim.receive(shown.from, 0, *tick, anim);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// On the host, once a tick commits: the objects not yet reported whose
    /// Send To is not Everyone, which each other game starts without, and
    /// those whose Host Decides changed.
    pub(crate) fn limits(
        &mut self,
        state: &NetState,
        scene: &ComponentScene,
        indices: &HashMap<String, usize>,
    ) -> Vec<NetCommand> {
        if state.status != NetStatus::Hosting {
            return Vec::new();
        }
        let mut decides = Vec::new();
        for slot in &mut self.slots {
            let now = sync_at(scene, indices, &slot.id).is_some_and(|sync| sync.host_decides);
            if now != slot.decides_told && state.owner(&slot.id).is_some() {
                slot.decides_told = now;
                decides.push((slot.id.clone(), now));
            }
        }
        let decides = (!decides.is_empty()).then_some(NetCommand::Decides { objects: decides });
        let mut objects = Vec::new();
        for slot in self.slots.iter_mut().filter(|slot| !slot.limit_told) {
            let shared = state.owner(&slot.id).is_some();
            if shared
                && indices
                    .get(&slot.id)
                    .is_some_and(|&index| limited(scene, index))
            {
                slot.limit_told = true;
                objects.push(slot.id.clone());
            }
        }
        let limits = (!objects.is_empty()).then_some(NetCommand::Limit { objects });
        decides.into_iter().chain(limits).collect()
    }

    /// After a tick commits on the host: what to tell the other games about
    /// objects they are, or are no longer, sent.
    pub(crate) fn relevance(
        &mut self,
        tick: &RelevanceTick<'_>,
        velocity: impl Fn(usize) -> Option<BodyVelocity>,
    ) -> Vec<NetCommand> {
        let state = tick.state;
        if state.status != NetStatus::Hosting || state.peers.is_empty() {
            for slot in &mut self.slots {
                slot.sent_to.clear();
            }
            return Vec::new();
        }
        for slot in &mut self.slots {
            slot.sent_to
                .retain(|(peer, _)| state.peers.binary_search(peer).is_ok());
        }
        let index_of: Vec<Option<usize>> = self
            .slots
            .iter()
            .map(|slot| tick.indices.get(&slot.id).copied())
            .collect();
        let owners: Vec<Option<u32>> = self
            .slots
            .iter()
            .map(|slot| state.owner(&slot.id))
            .collect();
        // An object once limited stays so for the driver, also when a live
        // edit sends it to everyone again.
        let any = self.slots.iter().any(|slot| slot.limit_told)
            || !state.forced.is_empty()
            || self
                .slots
                .iter()
                .any(|slot| slot.sent_to.iter().any(|(_, sent)| !sent));
        if !any {
            // Every game has everything; a later limit starts from here.
            for slot in &mut self.slots {
                if slot.sent_to.len() != state.peers.len() {
                    slot.sent_to = state.peers.iter().map(|&peer| (peer, true)).collect();
                }
            }
            return Vec::new();
        }
        let mut commands = Vec::new();
        let animators = OnceCell::new();
        let forced: Vec<Option<&BTreeMap<u32, bool>>> = self
            .slots
            .iter()
            .map(|slot| state.forced.get(&slot.id))
            .collect();
        // The nearest object above each that has a slot of its own.
        let above: Vec<Option<usize>> = index_of
            .iter()
            .map(|index| {
                let mut parent = tick.parents[(*index)?];
                while let Some(index) = parent {
                    if let Some(&slot) = self.index.get(&tick.scene.objects[index].id) {
                        return Some(slot);
                    }
                    parent = tick.parents[index];
                }
                None
            })
            .collect();
        let every = ((1.0 / (NEAR_CHECKS * tick.fixed_dt)).round() as u64).max(1);
        // At once when control of anything changed.
        let measure = tick.now.is_multiple_of(every) || self.measured_for != owners;
        let place = |index: usize| tick.world[index].w_axis.truncate();
        for &peer in &state.peers {
            let anchors: Vec<DVec3> = owners
                .iter()
                .zip(&index_of)
                .filter(|(owner, _)| **owner == Some(peer))
                .filter_map(|(_, index)| (*index).filter(|&index| tick.enabled[index]))
                .map(place)
                .collect();
            let before = |slot: usize| {
                let sent_to = &self.slots[slot].sent_to;
                let at = sent_to.binary_search_by_key(&peer, |(to, _)| *to).ok()?;
                Some(sent_to[at].1)
            };
            let mut why: Vec<Why> = (0..self.slots.len())
                .map(|slot| {
                    if owners[slot] == Some(peer) {
                        return Why::Controls;
                    }
                    match forced[slot].and_then(|peers| peers.get(&peer)) {
                        Some(true) => return Why::Wanted,
                        Some(false) => return Why::Never,
                        None => {}
                    }
                    let Some((index, sync)) = index_of[slot]
                        .and_then(|index| Some((index, net_sync_of(tick.scene, index)?)))
                    else {
                        return Why::Open;
                    };
                    match sync.send_to {
                        SendTo::Everyone => Why::Open,
                        SendTo::OwnerOnly => Why::Never,
                        SendTo::Near if anchors.is_empty() => Why::Open,
                        SendTo::Near => {
                            let had = before(slot);
                            if let Some(had) = had.filter(|_| !measure) {
                                return if had { Why::Wanted } else { Why::Far };
                            }
                            let mut reach = f64::from(sync.near_distance);
                            if had == Some(true) {
                                reach *= NEAR_MARGIN;
                            }
                            let at = place(index);
                            let near = anchors
                                .iter()
                                .any(|anchor| anchor.distance_squared(at) <= reach * reach);
                            if near {
                                Why::Wanted
                            } else {
                                Why::Far
                            }
                        }
                    }
                })
                .collect();
            // What a wanted object hangs from comes with it.
            for slot in 0..why.len() {
                let wants = why[slot];
                if wants < Why::Wanted {
                    continue;
                }
                let mut parent = above[slot];
                while let Some(up) = parent {
                    if wants == Why::Controls || why[up] != Why::Never {
                        why[up] = why[up].max(wants);
                    }
                    parent = above[up];
                }
            }
            let sent = |slot: usize| {
                let mut at = Some(slot);
                while let Some(slot) = at {
                    if why[slot] < Why::Open {
                        return false;
                    }
                    at = above[slot];
                }
                true
            };
            let decided: Vec<bool> = (0..why.len()).map(sent).collect();
            let (mut show, mut hide) = (Vec::new(), Vec::new());
            for (slot, &now) in decided.iter().enumerate() {
                let was = before(slot);
                // Net Sync on a spawned prefab's child has no owner, and is
                // not sent.
                if now == was.unwrap_or(!now) || owners[slot].is_none() {
                    continue;
                }
                if !now {
                    hide.push(self.slots[slot].id.clone());
                    continue;
                }
                let controls = owners[slot] == Some(peer);
                // A game has what it spawned, and everything not limited,
                // from the start.
                if was.is_none() {
                    let id = &self.slots[slot].id;
                    let spawned = parse_net_object_id(id).is_some_and(|(by, _)| by == peer);
                    if !self.slots[slot].limit_told || controls && spawned {
                        continue;
                    }
                }
                let Some(index) = index_of[slot] else {
                    continue;
                };
                let shown = self.shown(slot, index, tick, velocity(index), &animators);
                if controls {
                    commands.push(NetCommand::Show {
                        peer,
                        shown: vec![shown],
                    });
                } else {
                    show.push(shown);
                }
            }
            if !show.is_empty() {
                commands.push(NetCommand::Show { peer, shown: show });
            }
            if !hide.is_empty() {
                commands.push(NetCommand::Hide {
                    peer,
                    objects: hide,
                });
            }
            for (slot, sent) in decided.into_iter().enumerate() {
                let sent_to = &mut self.slots[slot].sent_to;
                match sent_to.binary_search_by_key(&peer, |(to, _)| *to) {
                    Ok(at) => sent_to[at].1 = sent,
                    Err(at) => sent_to.insert(at, (peer, sent)),
                }
            }
        }
        self.measured_for = owners;
        commands
    }

    /// The object as the game that controls it last sent it or, when nothing
    /// has arrived from that game, as it is here.
    fn shown<'a>(
        &self,
        slot: usize,
        index: usize,
        tick: &RelevanceTick<'a>,
        velocity: Option<BodyVelocity>,
        animators: &OnceCell<HashMap<&'a str, usize>>,
    ) -> Shown {
        let slot = &self.slots[slot];
        let owner = tick.state.owner(&slot.id).unwrap_or(HOST_PEER);
        let sync = net_sync_of(tick.scene, index);
        let sends_animator = sync.is_some_and(|sync| sync.sync_animator);
        let decides = sync.is_some_and(|sync| sync.host_decides);
        let newest = slot
            .ring
            .snapshots
            .back()
            .filter(|_| owner != HOST_PEER && !decides && slot.ring.from == owner);
        if let Some(newest) = newest {
            return Shown {
                from: owner,
                tick: newest.sent,
                pose: SyncPose {
                    object: slot.id.clone(),
                    translation: newest.translation.as_vec3().to_array(),
                    rotation: newest.rotation.as_quat().to_array(),
                    velocity: newest.velocity,
                },
                anim: slot.anim.newest(owner, &slot.id).filter(|_| sends_animator),
            };
        }
        let transform = &tick.committed[index];
        Shown {
            from: HOST_PEER,
            tick: tick.now,
            pose: SyncPose {
                object: slot.id.clone(),
                translation: transform.translation,
                rotation: rotation_quat(transform.rotation)
                    .normalize()
                    .as_quat()
                    .to_array(),
                velocity,
            },
            anim: animators
                .get_or_init(|| machines(tick.animations))
                .get(slot.id.as_str())
                .map(|&animation| &tick.animator_states[animation])
                .filter(|state| sends_animator && state.started)
                .map(|state| (tick.now, AnimFull::of(state).pose(&slot.id))),
        }
    }
}

/// The slots of objects this tick's events show again.
pub(super) fn shown_slots(runtime: &NetSyncRuntime, view: &NetView) -> BTreeSet<usize> {
    let mut found = BTreeSet::new();
    for event in view.events.iter() {
        match event {
            NetEvent::Status { .. } => found.clear(),
            NetEvent::Show(shown) => {
                found.extend(runtime.index.get(&shown.pose.object));
            }
            NetEvent::Hide { object } => {
                if let Some(slot) = runtime.index.get(object) {
                    found.remove(slot);
                }
            }
            _ => {}
        }
    }
    found
}

/// The number of states of a machine Animator.
pub(super) fn machine_states(animation: &ResolvedComponentAnimation) -> usize {
    match &animation.mode {
        ResolvedAnimatorMode::StateMachine(machine) => machine.states.len(),
        ResolvedAnimatorMode::SingleClip { .. } => 0,
    }
}
