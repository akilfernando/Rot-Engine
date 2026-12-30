//! Net Sync: the game that owns an object sends its local position and
//! rotation; every other game in the session shows it, smoothed.
//!
//! Each tick, after scripts and Nav Agents, an object owned elsewhere takes
//! the pose received two send intervals ago, blended between the poses
//! either side. Once the tick commits, the owner stages one `Sync` of its
//! objects whose pose changed, and of every one once a second. Memory is
//! bounded by the population's Net Sync objects: eight poses each.
//!
//! A Dynamic body is simulated only by the game that controls it; every
//! other game drives it to the received pose (`physics_net.rs`). Its
//! `Sync` carries its velocity too, which it keeps when control moves here.
//!
//! With **Host Decides** the host sends the object's pose whoever controls
//! it, and the game that controls it moves it by its script's `on_predict`
//! instead of the received poses (`component_predict.rs`).
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use glam::{DQuat, DVec3, EulerRot};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::net_sync::NetSync;
use rot_scene::Transform;

use crate::net::{
    NetCommand, NetEvent, NetState, NetView, Shown, SyncPose, HOST_PEER, MAX_SYNC_OBJECTS,
};
use crate::net_reach::Below;
use crate::physics::{BodyVelocity, PhysicsState};
use crate::predict_net::Place;

#[path = "net_anim.rs"]
mod anim;
#[path = "net_relevance.rs"]
mod relevance;
#[path = "net_stand.rs"]
mod stand;
pub(crate) use relevance::{NetHidden, RelevanceTick};
pub(crate) use stand::{About, PeerWarning};

/// Received poses kept per object.
const RING: usize = 8;
/// JSON bytes one pose takes besides its ID, generously.
const POSE_JSON_BYTES: usize = 128;
/// JSON bytes one velocity takes besides its ID, generously.
const VELOCITY_JSON_BYTES: usize = 128;
/// JSON bytes of poses in one `Sync`, well inside the 64 KiB frame.
const SYNC_JSON_BUDGET: usize = 48 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Snapshot {
    /// This game's tick when the pose arrived.
    at: u64,
    /// The sender's tick, to skip stale poses.
    sent: u64,
    translation: DVec3,
    rotation: DQuat,
    velocity: Option<BodyVelocity>,
}

impl Snapshot {
    /// A checked pose that arrived at `at`, sent at its sender's tick `sent`.
    fn of(pose: &SyncPose, at: u64, sent: u64) -> Self {
        let [x, y, z, w] = pose.rotation.map(f64::from);
        Self {
            at,
            sent,
            translation: DVec3::from_array(pose.translation.map(f64::from)),
            rotation: DQuat::from_xyzw(x, y, z, w).normalize(),
            velocity: pose.velocity,
        }
    }

    /// The local position and Euler rotation to write into a transform.
    fn local(translation: DVec3, rotation: DQuat) -> ([f32; 3], [f32; 3]) {
        let (z, y, x) = rotation.to_euler(EulerRot::ZYX);
        (
            translation.as_vec3().to_array(),
            [x as f32, y as f32, z as f32],
        )
    }
}

/// Poses from one peer, oldest first.
#[derive(Clone, Debug, Default)]
struct Ring {
    from: u32,
    snapshots: VecDeque<Snapshot>,
}

impl Ring {
    /// Only the pose an object is shown again at, so it does not slide there
    /// from where it was hidden. The pose is `shown.from`'s, with that game's
    /// tick: another one that moves the object by now counts its own ticks.
    fn shown(shown: &Shown, now: u64) -> Self {
        Self {
            from: shown.from,
            snapshots: [Snapshot::of(&shown.pose, now, shown.tick)].into(),
        }
    }

    fn push(&mut self, from: u32, snapshot: Snapshot) {
        if from != self.from {
            self.snapshots.clear();
            self.from = from;
        }
        if let Some(last) = self.snapshots.back() {
            if snapshot.sent <= last.sent {
                return;
            }
            if last.at == snapshot.at {
                self.snapshots.pop_back();
            }
        }
        self.snapshots.push_back(snapshot);
        if self.snapshots.len() > RING {
            self.snapshots.pop_front();
        }
    }

    /// The pose to show at `now`: two send intervals in the past, blended
    /// between the poses either side; the newest when `interpolate` is off
    /// or only one has arrived; the last one when they run out.
    fn sample(&self, now: u64, interval: u64, interpolate: bool) -> Option<(DVec3, DQuat)> {
        let newest = self.snapshots.back()?;
        let pose = |snapshot: &Snapshot| Some((snapshot.translation, snapshot.rotation));
        if !interpolate || self.snapshots.len() == 1 {
            return pose(newest);
        }
        let render = now as f64 - 2.0 * interval as f64;
        if render >= newest.at as f64 {
            return pose(newest);
        }
        let oldest = self.snapshots.front()?;
        if render <= oldest.at as f64 {
            return pose(oldest);
        }
        let (a, b) = self
            .snapshots
            .iter()
            .zip(self.snapshots.iter().skip(1))
            .find(|(_, b)| b.at as f64 > render)?;
        // After a pause the owner sent nothing while it stood still: hold
        // the earlier pose until one interval before the next.
        let start = if b.at - a.at > 2 * interval {
            (b.at - interval) as f64
        } else {
            a.at as f64
        };
        if render <= start {
            return pose(a);
        }
        let alpha = (render - start) / (b.at as f64 - start);
        Some((
            a.translation.lerp(b.translation, alpha),
            a.rotation.slerp(b.rotation, alpha).normalize(),
        ))
    }

    /// The velocity of the newest pose, when it carried one.
    fn velocity(&self) -> Option<BodyVelocity> {
        self.snapshots.back()?.velocity
    }
}

#[derive(Clone, Copy, Debug)]
struct Sent {
    tick: u64,
    translation: [f32; 3],
    rotation: [f32; 4],
}

#[derive(Clone, Debug)]
struct Slot {
    id: String,
    ring: Ring,
    /// Another game had a part in where the object is.
    placed: bool,
    /// Where another game last had it, and since which tick.
    put: Option<(Place, u64)>,
    sent: Option<Sent>,
    anim: anim::AnimSlot,
    /// While this game hides the object, the enabled flag scripts gave it.
    hidden: Option<bool>,
    /// On the host, whether each other game is sent it, by rising peer.
    sent_to: Vec<(u32, bool)>,
    /// On the host, the driver knows it is not sent to everyone.
    limit_told: bool,
    /// On the host, whether the driver last heard that the host decides.
    decides_told: bool,
}

impl Slot {
    fn new(id: String) -> Self {
        Self {
            id,
            ring: Ring::default(),
            placed: false,
            put: None,
            sent: None,
            anim: anim::AnimSlot::default(),
            hidden: None,
            sent_to: Vec::new(),
            limit_told: false,
            decides_told: false,
        }
    }
}

/// The Net Sync objects in the population: the scene's, and those spawned
/// while playing, added and removed as the population is rebuilt.
#[derive(Clone, Debug, Default)]
pub(crate) struct NetSyncRuntime {
    slots: Vec<Slot>,
    index: Arc<HashMap<String, usize>>,
    /// On the host, each slot's owner when Near was last measured.
    measured_for: Vec<Option<u32>>,
}

/// What a tick reads.
pub(crate) struct NetSyncTick<'a> {
    pub(crate) view: &'a NetView,
    /// The tick being computed.
    pub(crate) now: u64,
    pub(crate) fixed_dt: f64,
    pub(crate) scene: &'a ComponentScene,
    pub(crate) indices: &'a HashMap<String, usize>,
    pub(crate) committed: &'a [Transform],
    /// What is below and on each object, for poses that need a check.
    pub(crate) below: &'a dyn Fn() -> Rc<Below>,
}

/// Received poses and session changes, installed when the tick commits.
#[derive(Debug, Default)]
pub(crate) struct NetSyncWrites {
    rings: Vec<(usize, Ring)>,
    /// A status event started or ended a session.
    reset: bool,
    /// A peer joined: owners send every pose, the host its owner table.
    pub(crate) joined: bool,
    /// A received pose was staged.
    pub(crate) moved: bool,
    /// Where other games have objects this tick, by slot.
    put: Vec<(usize, (Place, u64))>,
    /// Whose poses were left out.
    pub(crate) warnings: Vec<PeerWarning>,
}

pub(crate) fn net_sync_of(scene: &ComponentScene, index: usize) -> Option<&NetSync> {
    scene.objects[index]
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::NetSync(sync) if component.enabled => Some(sync),
            _ => None,
        })
}

fn sync_at<'a>(
    scene: &'a ComponentScene,
    indices: &HashMap<String, usize>,
    id: &str,
) -> Option<&'a NetSync> {
    net_sync_of(scene, *indices.get(id)?)
}

/// Ticks between sends at `rate` per second.
pub(crate) fn interval_ticks(rate: u32, fixed_dt: f64) -> u64 {
    ((1.0 / (f64::from(rate.max(1)) * fixed_dt)).round() as u64).max(1)
}

/// The peer that decides where an object is: its owner, or with **Host
/// Decides** the host.
fn mover(state: &NetState, sync: Option<&NetSync>, id: &str) -> Option<u32> {
    let owner = state.owner(id)?;
    Some(if sync.is_some_and(|sync| sync.host_decides) {
        HOST_PEER
    } else {
        owner
    })
}

fn rotation_quat(rotation: [f32; 3]) -> DQuat {
    DQuat::from_euler(
        EulerRot::ZYX,
        f64::from(rotation[2]),
        f64::from(rotation[1]),
        f64::from(rotation[0]),
    )
}

/// Where each slot went when the population changed, `None` for one that is
/// gone.
#[derive(Debug, Default)]
pub(crate) struct SlotMoves(Vec<Option<usize>>);

impl SlotMoves {
    /// Staged rows of `(slot, what)` after the change.
    pub(super) fn follow<T>(&self, rows: &mut Vec<(usize, T)>) {
        rows.retain_mut(|(slot, _)| {
            let new = self.0.get(*slot).copied().flatten();
            *slot = new.unwrap_or(*slot);
            new.is_some()
        });
    }
}

impl NetSyncWrites {
    pub(crate) fn renumber(&mut self, moves: &SlotMoves) {
        moves.follow(&mut self.rings);
        moves.follow(&mut self.put);
    }
}

impl NetSyncRuntime {
    pub(crate) fn new(scene: &ComponentScene) -> Self {
        let slots: Vec<Slot> = scene
            .objects
            .iter()
            .filter(|object| {
                object
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::NetSync(_)))
            })
            .map(|object| Slot::new(object.id.clone()))
            .collect();
        let index = slots
            .iter()
            .enumerate()
            .map(|(slot, entry)| (entry.id.clone(), slot))
            .collect();
        Self {
            slots,
            measured_for: Vec::new(),
            index: Arc::new(index),
        }
    }

    /// After the population changes: a slot for every object with Net
    /// Sync, spawned ones included. Objects still present keep the poses
    /// they received and sent.
    ///
    /// Returns where each slot went, for what this tick has staged by slot.
    pub(crate) fn refresh(&mut self, scene: &ComponentScene) -> SlotMoves {
        let fresh = Self::new(scene);
        if fresh.slots.is_empty() && self.slots.is_empty() {
            return SlotMoves::default();
        }
        let moves = self.slots.iter().map(|slot| fresh.index.get(&slot.id));
        let moves = SlotMoves(moves.map(|slot| slot.copied()).collect());
        let mut old: HashMap<String, Slot> = std::mem::take(&mut self.slots)
            .into_iter()
            .map(|slot| (slot.id.clone(), slot))
            .collect();
        self.slots = fresh
            .slots
            .into_iter()
            .map(|slot| old.remove(&slot.id).unwrap_or(slot))
            .collect();
        self.index = fresh.index;
        moves
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    pub(crate) fn contains(&self, id: &str) -> bool {
        self.index.contains_key(id)
    }

    pub(crate) fn ids(&self) -> BTreeSet<String> {
        self.slots.iter().map(|slot| slot.id.clone()).collect()
    }

    /// Reads this tick's poses and writes each object owned elsewhere into
    /// `staged`. Returns what to install when the tick commits.
    pub(crate) fn step(
        &self,
        tick: &NetSyncTick<'_>,
        staged: &mut Option<Vec<Transform>>,
        object_enabled: impl Fn(usize) -> bool,
        plays: impl Fn(&str) -> bool,
    ) -> Option<NetSyncWrites> {
        if self.slots.is_empty() {
            return None;
        }
        let state = &tick.view.state;
        let mover = |id: &str| mover(state, sync_at(tick.scene, tick.indices, id), id);
        let mut writes = NetSyncWrites::default();
        let mut rings: HashMap<usize, Ring> = HashMap::new();
        for event in tick.view.events.iter() {
            match event {
                NetEvent::Status { .. } => {
                    writes.reset = true;
                    rings.clear();
                }
                NetEvent::PeerJoined(_) => writes.joined = true,
                NetEvent::Sync {
                    from,
                    tick: sent,
                    objects,
                } => {
                    if Some(*from) == state.id {
                        continue;
                    }
                    for pose in objects {
                        let Some(&slot) = self.index.get(&pose.object) else {
                            continue;
                        };
                        // Only the peer this game knows to decide moves it.
                        if mover(&pose.object) != Some(*from) {
                            continue;
                        }
                        let ring = rings.entry(slot).or_insert_with(|| {
                            if writes.reset {
                                Ring::default()
                            } else {
                                self.slots[slot].ring.clone()
                            }
                        });
                        ring.push(*from, Snapshot::of(pose, tick.now, *sent));
                    }
                }
                // An object starts over from the pose it is shown at.
                NetEvent::Show(shown) => {
                    if let Some(&slot) = self.index.get(&shown.pose.object) {
                        rings.insert(slot, Ring::shown(shown, tick.now));
                    }
                }
                NetEvent::Hide { object } => {
                    if let Some(&slot) = self.index.get(object) {
                        rings.insert(slot, Ring::default());
                    }
                }
                NetEvent::PeerLeft(_)
                | NetEvent::Message { .. }
                | NetEvent::ObjectMessage { .. }
                | NetEvent::LoadScene { .. }
                | NetEvent::SceneReady { .. }
                | NetEvent::SceneFailed { .. }
                | NetEvent::SceneLoaded { .. }
                | NetEvent::Dropped(_)
                | NetEvent::Input { .. }
                | NetEvent::Answer { .. }
                | NetEvent::Anim { .. }
                | NetEvent::Owner { .. }
                | NetEvent::Spawn { .. }
                | NetEvent::Despawn { .. }
                | NetEvent::Value { .. }
                | NetEvent::Found { .. }
                | NetEvent::SearchDone
                | NetEvent::Quality(_)
                | NetEvent::Warning(_) => {}
            }
        }
        if state.live() {
            let local = staged.as_deref().unwrap_or(tick.committed);
            let (warnings, left) = self.refuse(tick, local, &mut rings, writes.reset);
            writes.warnings = warnings;
            for (index, (translation, rotation)) in left {
                let transforms = staged.get_or_insert_with(|| tick.committed.to_vec());
                transforms[index].translation = translation;
                transforms[index].rotation = rotation;
                writes.moved = true;
            }
            for (slot_index, slot) in self.slots.iter().enumerate() {
                let Some(mover) = mover(&slot.id) else {
                    continue;
                };
                if Some(mover) == state.id || plays(&slot.id) {
                    continue;
                }
                let ring = match rings.get(&slot_index) {
                    Some(ring) => ring,
                    None if writes.reset => continue,
                    None => &slot.ring,
                };
                if ring.from != mover {
                    continue;
                }
                let Some(&index) = tick.indices.get(&slot.id) else {
                    continue;
                };
                let Some(sync) = net_sync_of(tick.scene, index) else {
                    continue;
                };
                if !object_enabled(index) {
                    continue;
                }
                let interval = interval_ticks(sync.send_rate, tick.fixed_dt);
                let Some((translation, rotation)) =
                    ring.sample(tick.now, interval, sync.interpolate)
                else {
                    continue;
                };
                let (translation, rotation) = Snapshot::local(translation, rotation);
                writes
                    .put
                    .push((slot_index, ((translation, rotation), tick.now)));
                let current = &staged.as_deref().unwrap_or(tick.committed)[index];
                if current.translation.map(f32::to_bits) == translation.map(f32::to_bits)
                    && current.rotation.map(f32::to_bits) == rotation.map(f32::to_bits)
                {
                    continue;
                }
                let transforms = staged.get_or_insert_with(|| tick.committed.to_vec());
                transforms[index].translation = translation;
                transforms[index].rotation = rotation;
                writes.moved = true;
            }
            // An object shown again takes its place at once, also when it
            // now belongs to this game, which carries on from there.
            for slot in relevance::shown_slots(self, tick.view) {
                let (Some(&index), Some(newest)) = (
                    tick.indices.get(&self.slots[slot].id),
                    rings.get(&slot).and_then(|ring| ring.snapshots.back()),
                ) else {
                    continue;
                };
                let (translation, rotation) = Snapshot::local(newest.translation, newest.rotation);
                writes.put.push((slot, ((translation, rotation), tick.now)));
                let transforms = staged.get_or_insert_with(|| tick.committed.to_vec());
                transforms[index].translation = translation;
                transforms[index].rotation = rotation;
                writes.moved = true;
            }
        }
        writes.rings = rings.into_iter().collect();
        (writes.reset || writes.joined || writes.moved || !writes.rings.is_empty())
            .then_some(writes)
    }

    /// Before the physics step: each Dynamic body another game controls is
    /// driven, and the rest are simulated. A body whose control arrives
    /// here keeps the last velocity its controller sent. `staged` is this
    /// tick's `step`, not yet committed.
    pub(crate) fn drive_bodies(
        &self,
        state: &NetState,
        staged: Option<&NetSyncWrites>,
        scene: &ComponentScene,
        indices: &HashMap<String, usize>,
        physics: &mut PhysicsState,
    ) {
        if !state.live() {
            physics.release_driven();
            return;
        }
        for (slot_index, slot) in self.slots.iter().enumerate() {
            let Some(&index) = indices.get(&slot.id) else {
                continue;
            };
            let driven = mover(state, net_sync_of(scene, index), &slot.id)
                .is_some_and(|mover| Some(mover) != state.id);
            let velocity = (!driven)
                .then(|| {
                    staged
                        .and_then(|writes| {
                            writes
                                .rings
                                .iter()
                                .find(|(staged, _)| *staged == slot_index)
                        })
                        .map_or(&slot.ring, |(_, ring)| ring)
                        .velocity()
                })
                .flatten();
            physics.set_driven(index, driven, velocity);
        }
    }

    pub(crate) fn commit(&mut self, writes: NetSyncWrites) {
        if writes.reset {
            for slot in &mut self.slots {
                slot.ring = Ring::default();
                slot.sent = None;
                slot.sent_to.clear();
                slot.limit_told = false;
                slot.decides_told = false;
            }
        }
        for (slot, ring) in writes.rings {
            self.slots[slot].placed |= !ring.snapshots.is_empty();
            self.slots[slot].ring = ring;
        }
        for (slot, put) in writes.put {
            let last = &mut self.slots[slot].put;
            if last.is_none_or(|(place, _)| place != put.0) {
                *last = Some(put);
            }
        }
    }

    /// After a tick commits: the `Sync` of this game's objects that are due,
    /// and when a peer joined, the host's owner table.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sends(
        &mut self,
        state: &NetState,
        now: u64,
        joined: bool,
        fixed_dt: f64,
        scene: &ComponentScene,
        indices: &HashMap<String, usize>,
        committed: &[Transform],
        object_enabled: impl Fn(usize) -> bool,
        velocity: impl Fn(usize) -> Option<BodyVelocity>,
    ) -> Vec<NetCommand> {
        if self.slots.is_empty() || !state.live() || state.peers.is_empty() {
            return Vec::new();
        }
        let mut commands = Vec::new();
        if joined && state.id == Some(HOST_PEER) {
            commands.extend(state.owners.iter().map(|(object, peer)| NetCommand::Owner {
                object: object.clone(),
                peer: *peer,
            }));
        }
        let refresh = ((1.0 / fixed_dt).round() as u64).max(1);
        let mut poses = Vec::new();
        for slot in &mut self.slots {
            let sync = sync_at(scene, indices, &slot.id);
            if mover(state, sync, &slot.id) != state.id {
                slot.sent = None;
                continue;
            }
            let Some((&index, sync)) = indices.get(&slot.id).zip(sync) else {
                continue;
            };
            if !object_enabled(index) {
                continue;
            }
            let transform = &committed[index];
            let rotation = rotation_quat(transform.rotation)
                .normalize()
                .as_quat()
                .to_array();
            let include = joined
                || slot.sent.is_none_or(|sent| {
                    let age = now.saturating_sub(sent.tick);
                    let changed = sent.translation.map(f32::to_bits)
                        != transform.translation.map(f32::to_bits)
                        || sent.rotation.map(f32::to_bits) != rotation.map(f32::to_bits);
                    age >= interval_ticks(sync.send_rate, fixed_dt) && (changed || age >= refresh)
                });
            if !include {
                continue;
            }
            slot.sent = Some(Sent {
                tick: now,
                translation: transform.translation,
                rotation,
            });
            poses.push(SyncPose {
                object: slot.id.clone(),
                translation: transform.translation,
                rotation,
                velocity: velocity(index),
            });
        }
        let mut chunk = Vec::new();
        let mut bytes = 0;
        for pose in poses {
            let size = pose.object.len()
                + POSE_JSON_BYTES
                + pose
                    .velocity
                    .map_or(0, |_| pose.object.len() + VELOCITY_JSON_BYTES);
            if chunk.len() == MAX_SYNC_OBJECTS || bytes + size > SYNC_JSON_BUDGET {
                commands.push(NetCommand::Sync {
                    tick: now,
                    objects: std::mem::take(&mut chunk),
                });
                bytes = 0;
            }
            bytes += size;
            chunk.push(pose);
        }
        if !chunk.is_empty() {
            commands.push(NetCommand::Sync {
                tick: now,
                objects: chunk,
            });
        }
        commands
    }

    /// Owners of the scene's Net Sync objects while in a session, for the
    /// editor's Play Values: (peer, whether it is this game).
    pub(crate) fn owners(
        &self,
        state: &NetState,
    ) -> std::collections::BTreeMap<String, (u32, bool)> {
        self.slots
            .iter()
            .filter_map(|slot| {
                let owner = state.owner(&slot.id)?;
                Some((slot.id.clone(), (owner, Some(owner) == state.id)))
            })
            .collect()
    }
}
