//! What the host leaves out of each game's frames: poses, Animators, shared
//! values and object messages of the objects its engine does not send there
//! (Net Sync's Send To and `host.net.set_visible`).
//!
//! Spawns, despawns and owners still go to every game, so that all of them
//! agree on what exists and who controls it. The shared values a game last
//! had are kept while an object is hidden from it; a `Show` is followed by
//! those that changed.
use super::*;
use rot_behavior::net::{Shown, MAX_SYNC_TRANSLATION};

/// Objects a game is not sent, each with the shared values it last had.
pub(super) type Hidden = BTreeMap<String, BTreeMap<String, Json>>;

/// One object in a `Show` frame: the game its pose is from, that game's
/// tick `k`, the ID, position and rotation, any velocity, and its Animator
/// with that one's tick.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct WireShown {
    from: u32,
    k: u64,
    o: String,
    p: [f32; 3],
    r: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    v: Option<([f32; 3], [f32; 3])>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    a: Option<(u64, WireAnim)>,
}

impl WireShown {
    fn of(shown: &Shown) -> Self {
        let mut pose = shown.pose.clone();
        // An object past what a pose may carry is shown at that limit.
        for value in &mut pose.translation {
            *value = value.clamp(-MAX_SYNC_TRANSLATION, MAX_SYNC_TRANSLATION);
        }
        if check_sync(std::slice::from_mut(&mut pose)).is_err() {
            pose.velocity = None;
        }
        let anim = shown
            .anim
            .as_ref()
            .filter(|(_, anim)| check_anim(std::slice::from_ref(anim)).is_ok());
        Self {
            from: shown.from,
            k: shown.tick,
            o: pose.object,
            p: pose.translation,
            r: pose.rotation,
            v: pose.velocity,
            a: anim.map(|(tick, anim)| (*tick, WireAnim::of(anim))),
        }
    }

    /// Checked like the `Sync` and `Anim` frames it stands for.
    fn checked(self) -> Result<Shown, Closed> {
        if self.from == 0 {
            return Err(Closed::Bad);
        }
        let mut pose = SyncPose {
            object: self.o,
            translation: self.p,
            rotation: self.r,
            velocity: self.v,
        };
        check_sync(std::slice::from_mut(&mut pose)).map_err(|_| Closed::Bad)?;
        let anim = match self.a {
            None => None,
            Some((tick, anim)) => {
                let anim = anim_poses(vec![anim])?.swap_remove(0);
                if anim.object != pose.object || !anim.full {
                    return Err(Closed::Bad);
                }
                Some((tick, anim))
            }
        };
        Ok(Shown {
            from: self.from,
            tick: self.k,
            pose,
            anim,
        })
    }
}

/// A `Show` from the host, as events.
pub(super) fn shown_events(objects: Vec<WireShown>) -> Result<Vec<NetEvent>, Closed> {
    if objects.is_empty() {
        return Err(Closed::Bad);
    }
    objects
        .into_iter()
        .map(|shown| shown.checked().map(NetEvent::Show))
        .collect()
}

/// A `Hide` from the host, as events.
pub(super) fn hide_events(objects: Vec<String>) -> Result<Vec<NetEvent>, Closed> {
    if objects.is_empty() {
        return Err(Closed::Bad);
    }
    objects
        .into_iter()
        .map(|object| {
            check_object_id(&object).map_err(|_| Closed::Bad)?;
            Ok(NetEvent::Hide { object })
        })
        .collect()
}

/// Frames for `items`, as few as fit; `wire` makes one from some of them.
fn split<T>(items: &[T], wire: &impl Fn(&[T]) -> Wire, frames: &mut Vec<u8>) {
    if items.is_empty() {
        return;
    }
    if let Some(bytes) = frame(&wire(items)) {
        frames.extend(bytes);
    } else if items.len() > 1 {
        let (first, rest) = items.split_at(items.len() / 2);
        split(first, wire, frames);
        split(rest, wire, frames);
    }
}

/// `wire` without what is hidden from a peer: `None` when nothing is left,
/// `Some(None)` when it goes as it is.
pub(super) fn without_hidden(wire: &Wire, hidden: &Hidden) -> Option<Option<Vec<u8>>> {
    if hidden.is_empty() {
        return Some(None);
    }
    let is_hidden = |object: &String| hidden.contains_key(object);
    match wire {
        Wire::Value { id, .. } | Wire::ObjectMsg { id, .. } if is_hidden(id) => None,
        Wire::Sync {
            from,
            tick,
            objects,
            velocities,
        } if objects.iter().any(|(object, ..)| is_hidden(object)) => {
            let objects: Vec<_> = objects
                .iter()
                .filter(|(object, ..)| !is_hidden(object))
                .cloned()
                .collect();
            let velocities = velocities
                .iter()
                .filter(|(object, ..)| !is_hidden(object))
                .cloned()
                .collect();
            (!objects.is_empty()).then(|| {
                frame(&Wire::Sync {
                    from: *from,
                    tick: *tick,
                    objects,
                    velocities,
                })
            })
        }
        Wire::Anim {
            from,
            tick,
            objects,
        } if objects.iter().any(|anim| is_hidden(&anim.o)) => {
            let objects: Vec<_> = objects
                .iter()
                .filter(|anim| !is_hidden(&anim.o))
                .cloned()
                .collect();
            (!objects.is_empty()).then(|| {
                frame(&Wire::Anim {
                    from: *from,
                    tick: *tick,
                    objects,
                })
            })
        }
        _ => Some(None),
    }
}

impl Hosting {
    /// What a game that is only now told of the scene starts without: every
    /// object that is not sent to everyone, none of whose values it has.
    pub(super) fn unseen(&self) -> Hidden {
        self.limited
            .iter()
            .map(|object| (object.clone(), BTreeMap::new()))
            .collect()
    }

    /// The shared values of `object` every game that is sent it has.
    fn values_of(&self, object: &str) -> BTreeMap<String, Json> {
        self.values
            .get(object)
            .into_iter()
            .flatten()
            .map(|(key, value)| (key.clone(), value.data.clone()))
            .collect()
    }
}

impl NetDriver {
    /// Objects the engine found are not sent to everyone. A game connected
    /// already has their values so far.
    pub(super) fn limit(&mut self, objects: Vec<String>) {
        if self.load.loading() {
            return;
        }
        let Role::Host(host) = &mut self.role else {
            return;
        };
        for object in objects {
            let controller = host.controller(&object);
            let values = host.values_of(&object);
            for peer in &mut host.peers {
                if peer.id != controller && !host.admitting.contains(&peer.id) {
                    peer.hidden
                        .entry(object.clone())
                        .or_insert_with(|| values.clone());
                }
            }
            host.limited.insert(object);
        }
    }

    pub(super) fn hide(&mut self, to: u32, objects: &[String]) {
        if self.load.loading() {
            return;
        }
        let Role::Host(host) = &mut self.role else {
            return;
        };
        let known: Vec<_> = objects
            .iter()
            .map(|object| (object.clone(), host.values_of(object)))
            .collect();
        let Some(peer) = host.peers.iter_mut().find(|peer| peer.id == to) else {
            return;
        };
        for (object, values) in known {
            // Values it was never sent stay unknown.
            peer.hidden.entry(object).or_insert(values);
        }
        let mut frames = Vec::new();
        let wire = |objects: &[String]| Wire::Hide {
            objects: objects.to_vec(),
        };
        split(objects, &wire, &mut frames);
        if peer.conn.queue(&frames).is_err() {
            drop_peer(host, &mut self.events, to);
        }
    }

    pub(super) fn show(&mut self, to: u32, shown: &[Shown]) {
        if self.load.loading() {
            return;
        }
        let Role::Host(host) = &mut self.role else {
            return;
        };
        let Some(index) = host.peers.iter().position(|peer| peer.id == to) else {
            return;
        };
        let mut frames = Vec::new();
        let wire = |shown: &[Shown]| Wire::Show {
            objects: shown.iter().map(WireShown::of).collect(),
        };
        split(shown, &wire, &mut frames);
        for shown in shown {
            let object = &shown.pose.object;
            let Some(known) = host.peers[index].hidden.remove(object) else {
                continue;
            };
            for wire in changed_values(host.values.get(object), object, known, to) {
                frames.extend(frame(&wire).expect("small frame"));
            }
        }
        if host.peers[index].conn.queue(&frames).is_err() {
            drop_peer(host, &mut self.events, to);
        }
    }
}

/// `Value` frames that bring a game that had the values `known` up to now.
fn changed_values(
    now: Option<&BTreeMap<String, Shared>>,
    object: &str,
    known: BTreeMap<String, Json>,
    to: u32,
) -> Vec<Wire> {
    // A game takes no value from itself.
    let from = |by: u32| Some(if by == to { HOST_ID } else { by });
    let removed = known
        .keys()
        .filter(|key| now.is_none_or(|now| !now.contains_key(*key)))
        .map(|key| Wire::Value {
            from: Some(HOST_ID),
            id: object.to_owned(),
            key: key.clone(),
            data: Json::Null,
        });
    let set = now
        .into_iter()
        .flatten()
        .filter(|(key, value)| known.get(*key) != Some(&value.data))
        .map(|(key, value)| Wire::Value {
            from: from(value.from),
            id: object.to_owned(),
            key: key.clone(),
            data: value.data.clone(),
        });
    removed.chain(set).collect()
}
