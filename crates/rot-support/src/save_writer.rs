//! The one thread that writes a Play session's changed save slots.
//!
//! A tick submits the latest contents of a slot and goes on; serializing,
//! the directory lock, the stale-writer check, the staged file, the rename,
//! the backup and the directory sync all happen here. A slot's writes land
//! in the order they were submitted. A newer change to a slot that has not
//! been started replaces the older one, so a slow disk costs fewer writes
//! rather than a longer queue.
//!
//! The stale-writer check compares the files with what this process last
//! knew of them. With writes queued that is known only once the write
//! before has finished, so a job names the write it follows, and the thread
//! looks up what that write left.
use crate::save_data::{SaveMap, SaveStore, SlotRevision};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a wait for the queue lasts before it says so.
pub const SLOW_WAIT: Duration = Duration::from_secs(5);
/// How long the end of a session waits in all before it leaves the thread
/// to finish by itself.
pub const LAST_WAIT: Duration = Duration::from_secs(30);

/// What the files of a slot hold before a write, by the session's account.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Follows {
    /// What the session read from disk.
    Read(SlotRevision),
    /// Whatever the submitted write or quarantine with this ticket leaves.
    Ticket(u64),
}

impl Default for Follows {
    fn default() -> Self {
        Self::Read(SlotRevision::default())
    }
}

/// What to do with a slot's files.
#[derive(Clone, Debug)]
pub enum Work {
    /// Write these contents, stamped with this Save Version.
    Write { data: Arc<SaveMap>, version: u32 },
    /// Move an unreadable slot's files aside.
    Quarantine,
}

/// How a submitted ticket stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Waiting,
    Done,
    Failed(String),
}

#[derive(Debug)]
struct Job {
    slot: String,
    ticket: u64,
    follows: Follows,
    work: Work,
}

#[derive(Debug, Default)]
struct State {
    queue: VecDeque<Job>,
    /// The slot and ticket being worked on.
    active: Option<(String, u64)>,
    last_ticket: u64,
    /// The last ticket finished for each slot and the files after it. A
    /// failed write leaves the files as it found them, so the next one
    /// follows it as if it had not been tried.
    landed: BTreeMap<String, (u64, SlotRevision)>,
    /// The last ticket that failed for each slot, until a later one ends.
    failed: BTreeMap<String, (u64, String)>,
    /// Someone waited [`LAST_WAIT`] in vain, and nothing has ended since.
    given_up: bool,
    closed: bool,
}

impl State {
    fn waiting(&self) -> impl Iterator<Item = (&str, u64)> {
        self.active
            .iter()
            .map(|(slot, ticket)| (slot.as_str(), *ticket))
            .chain(self.queue.iter().map(|job| (job.slot.as_str(), job.ticket)))
    }

    fn idle(&self) -> bool {
        self.active.is_none() && self.queue.is_empty()
    }
}

#[derive(Debug)]
struct Shared {
    store: SaveStore,
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Take jobs in order until the session closes with none left.
    fn run(&self) {
        let mut state = self.state();
        loop {
            let Some(job) = state.queue.pop_front() else {
                if state.closed {
                    return;
                }
                state = self
                    .changed
                    .wait(state)
                    .unwrap_or_else(|poison| poison.into_inner());
                continue;
            };
            state = self.perform(state, job);
        }
    }

    fn perform<'a>(&'a self, mut state: MutexGuard<'a, State>, job: Job) -> MutexGuard<'a, State> {
        let before = match &job.follows {
            Follows::Read(revision) => Some(revision.clone()),
            Follows::Ticket(ticket) => state
                .landed
                .get(&job.slot)
                .filter(|(landed, _)| landed == ticket)
                .map(|(_, revision)| revision.clone()),
        };
        state.active = Some((job.slot.clone(), job.ticket));
        drop(state);
        let (landed, result) = match before {
            // Another session wrote the slot since: never overwrite it.
            None => (None, Err(crate::save_data::changed_since_loaded())),
            Some(before) => {
                let mut revision = before.clone();
                let work = std::panic::AssertUnwindSafe(|| match &job.work {
                    Work::Write { data, version } => {
                        self.store.publish(&job.slot, &mut revision, data, *version)
                    }
                    Work::Quarantine => self
                        .store
                        .quarantine_empty(&job.slot, &before)
                        .map(|after| revision = after),
                });
                let result = std::panic::catch_unwind(work)
                    .unwrap_or_else(|_| Err(std::io::Error::other("the save writer stopped")));
                (Some(revision), result)
            }
        };
        // The last copy of a large slot is freed here, not on a tick.
        drop(job.work);
        let mut state = self.state();
        match result {
            Ok(()) => state.failed.remove(&job.slot),
            Err(error) => state
                .failed
                .insert(job.slot.clone(), (job.ticket, error.to_string())),
        };
        if let Some(revision) = landed {
            state.landed.insert(job.slot, (job.ticket, revision));
        }
        state.given_up = false;
        state.active = None;
        self.changed.notify_all();
        state
    }
}

/// A session's writer. Clones of the session share it; the thread starts
/// with the first write and ends with the last clone.
#[derive(Debug)]
pub struct SaveWriter {
    shared: Arc<Shared>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl SaveWriter {
    pub fn new(store: SaveStore) -> Self {
        Self {
            shared: Arc::new(Shared {
                store,
                state: Mutex::default(),
                changed: Condvar::new(),
            }),
            thread: Mutex::default(),
        }
    }

    /// A wait of [`LAST_WAIT`] ran out: ending the session does not wait
    /// again unless the disk has answered since.
    pub fn give_up(&self) {
        self.shared.state().given_up = true;
    }

    /// Queue work on a slot and return its ticket. Never waits for the disk,
    /// unless the system refuses the thread; then the work is done here.
    pub fn submit(&self, slot: &str, follows: Follows, work: Work) -> u64 {
        let mut state = self.shared.state();
        state.last_ticket += 1;
        let ticket = state.last_ticket;
        let replaced = state
            .queue
            .iter_mut()
            .rev()
            .find(|job| job.slot == slot)
            .filter(|job| follows == Follows::Ticket(job.ticket));
        if let Some(job) = replaced {
            // Not started yet: it takes the newer contents and still
            // follows what it followed.
            job.ticket = ticket;
            let replaced = std::mem::replace(&mut job.work, work);
            // Freeing a large slot takes a while; let the thread go on.
            drop(state);
            drop(replaced);
            return ticket;
        }
        state.queue.push_back(Job {
            slot: slot.to_owned(),
            ticket,
            follows,
            work,
        });
        drop(state);
        self.shared.changed.notify_all();
        self.start();
        ticket
    }

    fn start(&self) {
        let mut thread = self
            .thread
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if thread.is_some() {
            return;
        }
        let shared = Arc::clone(&self.shared);
        *thread = std::thread::Builder::new()
            .name("rot-save-writer".into())
            .spawn(move || shared.run())
            .ok();
        if thread.is_none() {
            let mut state = self.shared.state();
            while let Some(job) = state.queue.pop_front() {
                state = self.shared.perform(state, job);
            }
        }
    }

    /// How `ticket`, the latest a session submitted for `slot`, stands.
    pub fn outcome(&self, slot: &str, ticket: u64) -> Outcome {
        let state = self.shared.state();
        if let Some((_, error)) = state
            .failed
            .get(slot)
            .filter(|(failed, _)| *failed == ticket)
        {
            return Outcome::Failed(error.clone());
        }
        if state
            .waiting()
            .any(|(waiting, last)| waiting == slot && last >= ticket)
        {
            Outcome::Waiting
        } else {
            Outcome::Done
        }
    }

    /// Whether an earlier wait gave up and nothing has been written since.
    pub fn given_up(&self) -> bool {
        self.shared.state().given_up
    }

    /// Wait until nothing is queued, for at most `limit`. Returns the slots
    /// still to be written.
    pub fn wait(&self, limit: Duration) -> Vec<String> {
        let until = Instant::now() + limit;
        let mut state = self.shared.state();
        while !state.idle() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .shared
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(|poison| poison.into_inner())
                .0;
        }
        let mut slots: Vec<String> = state.waiting().map(|(slot, _)| slot.to_owned()).collect();
        slots.sort();
        slots.dedup();
        slots
    }
}

impl Drop for SaveWriter {
    /// Finish what is queued and end the thread. A disk that has not
    /// answered after [`LAST_WAIT`] is left to the thread, which finishes
    /// the write if the disk comes back before the process ends; the slot's
    /// files stay whole either way.
    fn drop(&mut self) {
        self.shared.state().closed = true;
        self.shared.changed.notify_all();
        let thread = self
            .thread
            .get_mut()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
        if let Some(thread) = thread {
            let given_up = self.given_up();
            let limit = if given_up { Duration::ZERO } else { LAST_WAIT };
            if self.wait(limit).is_empty() {
                let _ = thread.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::save_files::SaveDirectory;
    use serde_json::json;
    use std::path::PathBuf;

    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        store: SaveStore,
    }

    fn fixture() -> Fixture {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        Fixture {
            _temp: temp,
            root: base.join("Game").join("saves"),
            store: SaveStore::for_game(&base, "Game").unwrap(),
        }
    }

    impl Fixture {
        /// A disk that does not answer: nothing is written while it is held.
        fn hold(&self) -> std::fs::File {
            let directory = SaveDirectory::open(&self.root, true).unwrap().unwrap();
            directory.lock().unwrap()
        }

        fn value(&self, file: &str) -> serde_json::Value {
            let bytes = std::fs::read(self.root.join(file)).unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["data"]["n"].clone()
        }
    }

    fn work(n: usize) -> Work {
        Work::Write {
            data: Arc::new([("n".to_owned(), json!(n))].into_iter().collect()),
            version: 1,
        }
    }

    /// Returns once the thread has begun the only job there is.
    fn until_started(writer: &SaveWriter) {
        while writer.shared.state().active.is_none() {
            std::thread::yield_now();
        }
    }

    fn finish(writer: &SaveWriter) {
        assert!(writer.wait(Duration::from_secs(600)).is_empty());
    }

    #[test]
    fn many_changes_become_few_writes_with_the_last_value_on_disk() {
        let fixture = fixture();
        let writer = SaveWriter::new(fixture.store.clone());
        let held = fixture.hold();
        let first = writer.submit("a", Follows::default(), work(0));
        until_started(&writer);
        let mut last = first;
        for n in 1..=100 {
            last = writer.submit("a", Follows::Ticket(last), work(n));
            assert_eq!(writer.shared.state().queue.len(), 1);
        }
        assert_eq!(writer.outcome("a", first), Outcome::Waiting);
        assert_eq!(writer.outcome("a", last), Outcome::Waiting);
        drop(held);
        finish(&writer);
        assert_eq!(writer.outcome("a", last), Outcome::Done);
        // Two writes: the backup is the one before the last value.
        assert_eq!(fixture.value("a.json"), 100);
        assert_eq!(fixture.value("a.json.bak"), 0);
    }

    #[test]
    fn a_slots_writes_land_in_order_beside_another_slots() {
        let fixture = fixture();
        let writer = SaveWriter::new(fixture.store.clone());
        let mut last = [Follows::default(), Follows::default()];
        for n in 0..60 {
            for (slot, follows) in ["a", "b"].iter().zip(&mut last) {
                let ticket = writer.submit(slot, follows.clone(), work(n));
                *follows = Follows::Ticket(ticket);
            }
            if n % 7 == 0 {
                finish(&writer);
                assert_eq!(fixture.value("a.json"), n);
                assert_eq!(fixture.value("b.json"), n);
            }
        }
        finish(&writer);
        for (slot, follows) in ["a", "b"].iter().zip(last) {
            let Follows::Ticket(ticket) = follows else {
                panic!("submitted")
            };
            assert_eq!(writer.outcome(slot, ticket), Outcome::Done);
            assert_eq!(fixture.value(&format!("{slot}.json")), 59);
        }
    }

    #[test]
    fn dropping_the_writer_finishes_what_is_queued() {
        let fixture = fixture();
        let writer = SaveWriter::new(fixture.store.clone());
        let held = fixture.hold();
        let slots: Vec<String> = (0..8).map(|n| format!("slot-{n}")).collect();
        for (n, slot) in slots.iter().enumerate() {
            let ticket = writer.submit(slot, Follows::default(), work(100));
            writer.submit(slot, Follows::Ticket(ticket), work(n));
        }
        std::thread::scope(|scope| {
            scope.spawn(move || drop(held));
            drop(writer);
        });
        for (n, slot) in slots.iter().enumerate() {
            assert_eq!(fixture.value(&format!("{slot}.json")), n);
        }
    }

    #[test]
    fn a_failed_write_is_reported_and_the_next_one_goes_on_from_it() {
        let fixture = fixture();
        let writer = SaveWriter::new(fixture.store.clone());
        // A file stands where the game's folder should be.
        let game = fixture.root.parent().unwrap();
        std::fs::write(game, "in the way").unwrap();
        let first = writer.submit("a", Follows::default(), work(1));
        finish(&writer);
        assert!(matches!(writer.outcome("a", first), Outcome::Failed(_)));
        // Asking again, as a copy of the session may, says the same.
        assert!(matches!(writer.outcome("a", first), Outcome::Failed(_)));
        std::fs::remove_file(game).unwrap();
        let second = writer.submit("a", Follows::Ticket(first), work(2));
        finish(&writer);
        assert_eq!(writer.outcome("a", second), Outcome::Done);
        assert_eq!(fixture.value("a.json"), 2);
        let third = writer.submit("a", Follows::Ticket(second), work(3));
        finish(&writer);
        assert_eq!(writer.outcome("a", third), Outcome::Done);
        assert_eq!(fixture.value("a.json"), 3);
        assert_eq!(fixture.value("a.json.bak"), 2);
    }

    #[test]
    fn another_writers_save_is_never_overwritten() {
        let fixture = fixture();
        let writer = SaveWriter::new(fixture.store.clone());
        let first = writer.submit("a", Follows::default(), work(1));
        finish(&writer);
        // Another process changes the slot behind this one's queue.
        let theirs = [("n".to_owned(), json!("theirs"))].into_iter().collect();
        let loaded = fixture.store.load("a").unwrap();
        fixture.store.write("a", &loaded.revision, &theirs).unwrap();
        let second = writer.submit("a", Follows::Ticket(first), work(2));
        let third = writer.submit("a", Follows::Ticket(second), work(3));
        finish(&writer);
        assert_eq!(
            writer.outcome("a", third),
            Outcome::Failed("save slot changed since it was loaded".into())
        );
        assert_eq!(fixture.value("a.json"), "theirs");
        // Nor by a copy of the session that missed a later write.
        let loaded = fixture.store.load("a").unwrap();
        let fourth = writer.submit("a", Follows::Read(loaded.revision), work(4));
        finish(&writer);
        assert_eq!(writer.outcome("a", fourth), Outcome::Done);
        let copy = writer.submit("a", Follows::Ticket(third), work(5));
        finish(&writer);
        assert!(matches!(writer.outcome("a", copy), Outcome::Failed(_)));
        assert_eq!(fixture.value("a.json"), 4);
    }

    #[test]
    fn a_disk_that_does_not_answer_is_named_and_can_be_left_behind() {
        let fixture = fixture();
        let writer = SaveWriter::new(fixture.store.clone());
        let held = fixture.hold();
        writer.submit("a", Follows::default(), work(1));
        writer.submit("b", Follows::default(), work(2));
        assert_eq!(writer.wait(Duration::ZERO), ["a", "b"]);
        writer.give_up();
        // Returns although the lock is still held.
        drop(writer);
        drop(held);
        // The thread goes on by itself.
        while !fixture.root.join("b.json").exists() {
            std::thread::yield_now();
        }
        assert_eq!(fixture.value("a.json"), 1);
        assert_eq!(fixture.value("b.json"), 2);
    }
}
