//! Whose share of a limit a call uses up.
//!
//! Scripts share their limits: so many calls, queries and spawns a tick,
//! so many coroutines at once. Code that runs for what another game sent
//! must not use up what the game's own code needs, or a player could end
//! the game with messages. So each limit holds for each of three kinds of
//! work by itself: the game's own, handling messages and shared values, and
//! handling who came and went. What one of them does past the limit fails
//! as it always did.
use std::cell::Cell;

macro_rules! limits {
    ($($limit:ident),* $(,)?) => {
        /// A limit on what scripts do in one tick. Each is both read with
        /// [`Shares::used`] and noted with [`Shares::note`]; the test
        /// `every_limit_is_kept_apart` has a row for each.
        #[derive(Clone, Copy, Debug)]
        pub(crate) enum Limit {
            $($limit),*
        }

        impl Limit {
            pub(crate) const ALL: &[Self] = &[$(Self::$limit),*];
        }
    };
}

limits! {
    NetCalls,
    ValueSets,
    Spawns,
    Despawns,
    Cues,
    Sounds,
    Particles,
    Sprites,
    Tiles,
    Adds,
    Noises,
    Logs,
    Queries,
}

const LIMITS: usize = Limit::ALL.len();

/// What a script runs for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Work {
    #[default]
    Own,
    /// A message or a shared value of this peer.
    Message(u32),
    /// This peer joined, left or loaded a scene.
    Coming(u32),
}

impl Work {
    pub(crate) const KINDS: usize = 3;

    pub(crate) fn kind(self) -> usize {
        match self {
            Self::Own => 0,
            Self::Message(_) => 1,
            Self::Coming(_) => 2,
        }
    }

    pub(crate) fn is_own(self) -> bool {
        self == Self::Own
    }

    /// The peer it is for.
    pub(crate) fn peer(self) -> Option<u32> {
        match self {
            Self::Own => None,
            Self::Message(peer) | Self::Coming(peer) => Some(peer),
        }
    }
}

/// What each kind of work has used of a tick's limits.
#[derive(Debug, Default)]
pub(crate) struct Shares {
    work: Cell<Work>,
    /// By limit, for messages and for comings. The rest is the game's own.
    used: [[Cell<usize>; Work::KINDS - 1]; LIMITS],
}

impl Shares {
    pub(crate) fn work(&self) -> Work {
        self.work.get()
    }

    /// Scripts work for `work` from here on. Returns what it was before.
    pub(crate) fn begin(&self, work: Work) -> Work {
        self.work.replace(work)
    }

    /// How much of `all` that was used this tick is the share of the work
    /// at hand.
    pub(crate) fn used(&self, limit: Limit, all: usize) -> usize {
        let used = &self.used[limit as usize];
        match self.work.get().kind() {
            0 => all.saturating_sub(used.iter().map(Cell::get).sum()),
            kind => used[kind - 1].get(),
        }
    }

    /// The work at hand used `count` more.
    pub(crate) fn note(&self, limit: Limit, count: usize) {
        if let Some(kind) = self.work.get().kind().checked_sub(1) {
            let used = &self.used[limit as usize][kind];
            used.set(used.get().saturating_add(count));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_of_work_has_the_whole_of_a_limit() {
        let shares = Shares::default();
        let mut all = 0;
        let mut spend = |work, count| {
            shares.begin(work);
            all += count;
            shares.note(Limit::Cues, count);
            shares.used(Limit::Cues, all)
        };
        assert_eq!(spend(Work::Own, 3), 3);
        assert_eq!(spend(Work::Message(2), 60), 60);
        assert_eq!(spend(Work::Message(3), 4), 64);
        assert_eq!(spend(Work::Coming(2), 1), 1);
        assert_eq!(spend(Work::Own, 2), 5);
        assert_eq!(shares.used(Limit::Sounds, 7), 7, "each limit by itself");
    }
}
