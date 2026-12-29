//! The frames of Net Sync's **Host Decides**: a client's input for an object
//! it plays, and the host's answer. Both go by the fast path where it is
//! open. Neither is repeated by TCP: each `Input` carries the ticks of the
//! ones before it, and a newer `Answer` says everything an older one did.
//!
//! An `Input` that is wrong in any way is dropped, and nobody with it.
use super::*;
use rot_behavior::net_predict::PredictInput;

/// `Input` frames taken from one game in a poll, besides one for each object
/// it plays, which is what an honest game sends in a tick. The engine takes
/// at most `MAX_SYNC_EVENTS_PER_TICK` in all.
const MAX_INPUTS_PER_POLL: usize = 64;

impl Hosting {
    /// How many objects the host decides about `peer` plays.
    fn played_by(&self, peer: u32) -> usize {
        let objects = self.decides.iter();
        objects
            .filter(|object| self.controller(object) == peer)
            .count()
    }
}

impl NetDriver {
    /// Objects whose poses from other games the host no longer takes, or
    /// takes again.
    pub(super) fn decides(&mut self, objects: Vec<(String, bool)>) {
        if self.load.loading() {
            return;
        }
        if let Role::Host(host) = &mut self.role {
            for (object, decides) in objects {
                if decides {
                    // Nothing a client sent of it is sent on again.
                    host.settling.forget(&object);
                    host.decides.insert(object);
                } else {
                    host.decides.remove(&object);
                }
            }
        }
    }

    /// This game's input for an object it plays.
    pub(super) fn input(&mut self, object: String, number: u64, inputs: Vec<PredictInput>) {
        let Ok(runs) = serde_json::to_value(InputRuns(inputs)) else {
            return;
        };
        self.message_host(&Wire::Input {
            o: object,
            k: number,
            i: runs,
        });
    }

    /// The host's answer to `peer`: its tick, the last input it used and
    /// the state after it.
    pub(super) fn answer(
        &mut self,
        peer: u32,
        object: String,
        (tick, used): (u64, u64),
        state: &PredictState,
    ) {
        if self.load.loading() || !matches!(self.role, Role::Host(_)) {
            return;
        }
        let wire = Wire::Answer {
            o: object,
            k: tick,
            u: used,
            s: state.clone(),
        };
        self.with_host(|driver, host| driver.spread_message(host, &wire, (HOST_ID, Some(peer))));
    }

    /// Takes a client's input if it is that client's to give. What its
    /// actions may be is checked by the engine, which knows them.
    pub(super) fn peer_input(
        &mut self,
        host: &mut Hosting,
        from: u32,
        (object, number, inputs): (String, u64, &Json),
        size: usize,
    ) {
        let Some(at) = host.peers.iter().position(|peer| peer.id == from) else {
            return;
        };
        let taken = host.peers[at].inputs + 1;
        host.peers[at].inputs = taken;
        // Counted once a poll, when a game has sent as many.
        if taken == MAX_INPUTS_PER_POLL + 1 {
            host.peers[at].input_room = taken + host.played_by(from);
        }
        // While this game does not tick, nothing would run them in time.
        let past = taken > MAX_INPUTS_PER_POLL && taken >= host.peers[at].input_room;
        if past || self.events.servicing {
            return;
        }
        if check_object_id(&object).is_err()
            || !host.decides.contains(&object)
            || host.claim(from, &object) != Claim::Controls
        {
            return;
        }
        let Some(InputRuns(inputs)) = InputRuns::read(inputs) else {
            return;
        };
        let event = NetEvent::Input {
            from,
            object,
            number,
            inputs: inputs.into_iter().map(Arc::new).collect(),
        };
        self.events.push_frame(event, size);
    }

    /// Takes the host's answer; the state was checked as it was read.
    pub(super) fn take_answer(
        &mut self,
        (object, tick, used, state): (String, u64, u64, PredictState),
        size: usize,
    ) -> Result<(), Closed> {
        check_object_id(&object).map_err(|_| Closed::Bad)?;
        if !self.events.servicing {
            let event = NetEvent::Answer {
                object,
                tick,
                used,
                state: Arc::new(state),
            };
            self.events.push_frame(event, size);
        }
        Ok(())
    }
}
