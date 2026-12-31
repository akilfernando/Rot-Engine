//! What the running scene has loaded by address (`host.assets`), who holds
//! it, and when it goes.
//!
//! A load is read on another thread from the end of the tick that asked. The
//! tick that tells the script is fixed then ([`LOAD_TICKS`] later unless the
//! script gave a number), and it waits for the files when they are not ready:
//! a slow disk holds the game up, and changes no result.
//!
//! The scene owns what it loaded. An asset stays while a script holds a
//! handle to it. After that each of its files stays while an object names it
//! or can place what does.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, PoisonError, Weak};

use rot_scene::component_edit::CarriedAssets;
use rot_scene::component_scene::ComponentScene;

use crate::addressed::{Addressed, AddressedFiles, Joined};
use crate::part_assets::{AssetFiles, PartContent};
use crate::{Clips, CollisionMeshes};

/// Ticks from a load to its answer, unless the script gives a number.
pub(crate) const LOAD_TICKS: u64 = 30;
pub(crate) const MAX_LOAD_TICKS: u64 = 36_000;
/// Handles a scene can hold at once.
pub(crate) const MAX_HANDLES: usize = 4096;
/// Ticks between two looks at whether an object still uses the files of an
/// asset that no script holds.
const LOOK_AGAIN: u64 = 15;

/// Reads the files of one asset, once, for whoever comes first.
struct Read {
    state: Mutex<State>,
    done: Condvar,
}

enum State {
    Waiting(AssetFiles, Arc<dyn AddressedFiles>),
    Running,
    Done(Result<Arc<PartContent>, String>),
}

impl std::fmt::Debug for Read {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Read")
    }
}

impl Read {
    fn new(files: AssetFiles, reader: Arc<dyn AddressedFiles>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::Waiting(files, reader)),
            done: Condvar::new(),
        })
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Read the files, unless another thread does or did.
    fn run(&self) {
        let (files, reader) = {
            let mut state = self.state();
            if !matches!(*state, State::Waiting(..)) {
                return;
            }
            match std::mem::replace(&mut *state, State::Running) {
                State::Waiting(files, reader) => (files, reader),
                _ => unreachable!("checked above"),
            }
        };
        let read = || reader.load(&files);
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
            .unwrap_or_else(|_| Err("The asset could not be read.".into()));
        *self.state() = State::Done(read);
        self.done.notify_all();
    }

    /// The files, waiting for them or reading them here.
    fn finish(&self) -> Result<Arc<PartContent>, String> {
        self.run();
        let mut state = self.state();
        loop {
            if let State::Done(read) = &*state {
                return read.clone();
            }
            state = self
                .done
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Begin `reads` on other threads. One that is let go before a thread comes
/// to it is not read.
fn begin(reads: Vec<Weak<Read>>) {
    if reads.is_empty() {
        return;
    }
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    let threads = reads.len().min(processors.saturating_sub(1).max(1));
    let reads = Arc::new(Mutex::new(reads.into_iter()));
    for _ in 0..threads {
        let reads = Arc::clone(&reads);
        let work = move || loop {
            let next = reads.lock().unwrap_or_else(PoisonError::into_inner).next();
            match next {
                Some(read) => read.upgrade().iter().for_each(|read| read.run()),
                None => return,
            }
        };
        // Without a thread the tick that needs an asset reads it.
        let _ = std::thread::Builder::new()
            .name("asset-load".into())
            .spawn(work);
    }
}

#[derive(Clone, Debug, Default)]
struct Entry {
    /// What is in memory of it.
    content: Option<Arc<PartContent>>,
    /// All of it is, not only what an object still uses.
    whole: bool,
    /// The tick that tells the scripts, while it is read.
    coming: Option<(u64, Arc<Read>)>,
    /// The handles scripts have of it.
    handles: BTreeSet<u64>,
    /// Those of them that keep it for the next scene.
    keeping: BTreeSet<u64>,
    /// The scene before kept it, and no script here has loaded it.
    arrived: bool,
}

impl Entry {
    /// Whether a script has it, or kept it from the scene before.
    fn is_held(&self) -> bool {
        !self.handles.is_empty() || self.arrived
    }
}

/// What scripts asked of `host.assets` in one pass, in order.
#[derive(Debug)]
pub(crate) enum AssetWrite {
    Load {
        address: String,
        handle: u64,
        ticks: u64,
    },
    /// The script was told how the load went.
    Told(u64),
    Release(u64),
    Keep(u64),
}

/// How far the asset of a handle is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Waiting,
    Ready,
    Failed(String),
    /// Released, or of another scene.
    Gone,
}

/// An asset loaded by address, for the Profiler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedAsset {
    pub address: String,
    pub state: LoadedState,
    /// Bytes of its files in memory. A file that two assets use counts to
    /// both.
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadedState {
    Loading,
    /// A script holds it.
    Held,
    /// No script holds it, and an object uses it.
    InUse,
}

/// The assets of one scene. Scripts see them as they were when the tick
/// began.
#[derive(Clone, Debug, Default)]
pub(crate) struct AssetLoads {
    /// By address key.
    entries: BTreeMap<String, Entry>,
    /// Loads that failed, by handle, until the script is told.
    failed: BTreeMap<u64, String>,
    /// Handles whose script is still to be told.
    untold: BTreeSet<u64>,
    /// The last handle given out. A pass that fails does not give its
    /// handles back.
    serial: Rc<Cell<u64>>,
    /// Loads the committed tick asked for.
    fresh: BTreeSet<String>,
    /// Something was released since the last look at what is used.
    released: bool,
}

/// An asset that goes with the game into the next scene.
#[derive(Clone, Debug)]
pub(crate) struct Leaving {
    key: String,
    /// Holds the files until the next scene has them.
    content: Arc<PartContent>,
    kept: bool,
}

impl AssetLoads {
    /// What goes to the next scene: assets a script kept, and with `objects`
    /// all others, as an object that goes along may use them.
    fn leaving(&self, objects: bool) -> Vec<Leaving> {
        let held = self.entries.iter().filter_map(|(key, entry)| {
            // For one scene change: a script there loads it to have it on.
            let kept = !entry.keeping.is_empty();
            let content = entry.content.as_ref().filter(|_| kept || objects)?;
            Some(Leaving {
                key: key.clone(),
                content: Arc::clone(content),
                kept,
            })
        });
        held.collect()
    }

    /// Have what came from the scene before, read as this scene does. It is
    /// in memory, but for files that only the scene before had itself.
    fn arrived(&mut self, from: &[Leaving], all: &Addressed) {
        for Leaving { key, content, kept } in from {
            let Some(asset) = all.get(key) else { continue };
            let Ok(own) = all.files().load(&content.files) else {
                continue;
            };
            let entry = Entry {
                whole: content.files == asset.files,
                content: Some(own),
                arrived: *kept,
                ..Entry::default()
            };
            self.entries.insert(key.clone(), entry);
            self.released = true;
        }
    }

    pub(crate) fn next_handle(&self) -> u64 {
        self.serial.set(self.serial.get() + 1);
        self.serial.get()
    }

    pub(crate) fn handles(&self) -> usize {
        let entries = self.entries.values();
        entries.map(|entry| entry.handles.len()).sum::<usize>() + self.failed.len()
    }

    /// What is in memory, for the world and its host.
    pub(crate) fn content(&self) -> impl Iterator<Item = &Arc<PartContent>> {
        self.entries
            .values()
            .filter_map(|entry| entry.content.as_ref())
    }

    /// The keys of the assets that are in memory as a whole.
    pub(crate) fn whole(&self) -> BTreeSet<String> {
        let entries = self.entries.iter().filter(|(_, entry)| entry.whole);
        entries.map(|(key, _)| key.clone()).collect()
    }

    pub(crate) fn answer(&self, handle: u64) -> Answer {
        if let Some(problem) = self.failed.get(&handle) {
            return Answer::Failed(problem.clone());
        }
        let mut entries = self.entries.values();
        match entries.find(|entry| entry.handles.contains(&handle)) {
            Some(entry) if entry.whole => Answer::Ready,
            Some(_) => Answer::Waiting,
            None => Answer::Gone,
        }
    }

    /// The same for a pass that staged `writes`.
    pub(crate) fn answer_after(&self, handle: u64, writes: &[AssetWrite]) -> Answer {
        let mut answer = self.answer(handle);
        for write in writes {
            match write {
                AssetWrite::Load { handle: new, .. } if *new == handle => answer = Answer::Waiting,
                AssetWrite::Release(gone) if *gone == handle => answer = Answer::Gone,
                _ => {}
            }
        }
        answer
    }

    /// Take what the scripts of the committed tick `tick` asked for.
    pub(crate) fn commit(&mut self, writes: Vec<AssetWrite>, all: Option<&Addressed>, tick: u64) {
        for write in writes {
            match write {
                AssetWrite::Load {
                    address,
                    handle,
                    ticks,
                } => {
                    self.untold.insert(handle);
                    let found = match all {
                        Some(all) => all.find(&address).map(|(key, asset)| (all, key, asset)),
                        None => Err(crate::addressed::nobody_has(&address)),
                    };
                    let (all, key, asset) = match found {
                        Ok(found) => found,
                        Err(problem) => {
                            self.failed.insert(handle, problem);
                            continue;
                        }
                    };
                    let entry = self.entries.entry(key.to_owned()).or_default();
                    entry.handles.insert(handle);
                    // It is this scene's again.
                    entry.arrived = false;
                    let tick = tick.saturating_add(ticks);
                    match &mut entry.coming {
                        Some((due, _)) => *due = (*due).min(tick),
                        None if entry.whole => {}
                        None => {
                            entry.coming =
                                Some((tick, Read::new(asset.files.clone(), all.files())));
                            self.fresh.insert(key.to_owned());
                        }
                    }
                }
                AssetWrite::Told(handle) => {
                    self.untold.remove(&handle);
                    self.failed.remove(&handle);
                }
                AssetWrite::Release(handle) => self.release(handle),
                AssetWrite::Keep(handle) => {
                    let mut entries = self.entries.values_mut();
                    if let Some(entry) = entries.find(|entry| entry.handles.contains(&handle)) {
                        entry.keeping.insert(handle);
                    }
                }
            }
        }
    }

    fn release(&mut self, handle: u64) {
        self.failed.remove(&handle);
        self.untold.remove(&handle);
        let mut entries = self.entries.iter_mut();
        let Some((key, entry)) =
            entries.find_map(|(key, entry)| entry.handles.remove(&handle).then_some((key, entry)))
        else {
            return;
        };
        entry.keeping.remove(&handle);
        if !entry.handles.is_empty() {
            return;
        }
        self.released = true;
        // Nobody waits for it: a thread need not read it.
        entry.coming = None;
        self.fresh.remove(key);
        if entry.content.is_none() {
            let key = key.clone();
            self.entries.remove(&key);
        }
    }

    /// Begin to read what the last tick asked for.
    pub(crate) fn begin(&mut self) {
        let fresh = std::mem::take(&mut self.fresh);
        let reads = fresh.iter().filter_map(|key| {
            let (_, read) = self.entries.get(key)?.coming.as_ref()?;
            Some(Arc::downgrade(read))
        });
        begin(reads.collect());
    }

    /// Whether tick `next` tells a script of an asset that is not in yet.
    pub(crate) fn is_due(&self, next: u64) -> bool {
        let mut coming = self
            .entries
            .values()
            .filter_map(|entry| entry.coming.as_ref());
        coming.any(|(tick, _)| *tick <= next)
    }

    /// Take in what tick `next` tells the scripts of, waiting for it.
    pub(crate) fn arrive(&mut self, next: u64) {
        let failed = &mut self.failed;
        self.entries.retain(|_, entry| {
            let Some((_, read)) = entry.coming.take_if(|(tick, _)| *tick <= next) else {
                return true;
            };
            match read.finish() {
                Ok(content) => {
                    entry.content = Some(content);
                    entry.whole = true;
                }
                Err(problem) => {
                    entry.keeping.clear();
                    let handles = std::mem::take(&mut entry.handles);
                    failed.extend(handles.into_iter().map(|handle| (handle, problem.clone())));
                }
            }
            entry.content.is_some()
        });
    }

    /// Have an asset that a tick read because it placed a prefab of it.
    pub(crate) fn fetched(&mut self, key: &str, content: Arc<PartContent>) {
        let entry = self.entries.entry(key.to_owned()).or_default();
        entry.content = Some(content);
        entry.whole = true;
        entry.coming = None;
        self.fresh.remove(key);
        self.released = true;
    }

    /// Let go of the loads whose script went before it was told. `waiting`
    /// are the handles that a script still waits for.
    fn forget_lost(&mut self, waiting: &BTreeSet<u64>) {
        let lost: Vec<u64> = self.untold.difference(waiting).copied().collect();
        lost.into_iter().for_each(|handle| self.release(handle));
    }

    /// Whether to look, after `tick`, at what objects use.
    pub(crate) fn looks(&self, tick: u64) -> bool {
        let unheld = |entry: &Entry| !entry.is_held() && entry.content.is_some();
        (self.released || tick.is_multiple_of(LOOK_AGAIN)) && self.entries.values().any(unheld)
    }

    /// Let go of the files that no script holds and that no object needs.
    /// `needed` are those the objects need. Returns whether any went.
    pub(crate) fn let_go(&mut self, needed: &AssetFiles, reader: &dyn AddressedFiles) -> bool {
        self.released = false;
        // A file that another asset holds is not on this one's account.
        let mut others = AssetFiles::default();
        for entry in self.entries.values().filter(|entry| entry.is_held()) {
            let content = entry.content.iter();
            content.for_each(|content| others.extend(&content.files));
        }
        let mut went = false;
        self.entries.retain(|_, entry| {
            let Some(content) = entry.content.as_ref().filter(|_| !entry.is_held()) else {
                return true;
            };
            let used = content.files.within(needed).without(&others);
            if used.is_empty() {
                went |= !content.files.is_empty();
                return false;
            }
            if used != content.files {
                went = true;
                entry.whole = false;
                // They are in memory, so nothing is read.
                entry.content = reader.load(&used).ok();
            }
            entry.content.is_some()
        });
        went
    }

    /// What is loaded, by address.
    pub(crate) fn list<'a>(&'a self, all: &'a Addressed) -> impl Iterator<Item = LoadedAsset> + 'a {
        self.entries.iter().filter_map(|(key, entry)| {
            let state = match () {
                () if entry.coming.is_some() => LoadedState::Loading,
                () if entry.is_held() => LoadedState::Held,
                () => LoadedState::InUse,
            };
            Some(LoadedAsset {
                address: all.get(key)?.address.clone(),
                state,
                bytes: entry.content.as_ref().map_or(0, |content| content.bytes),
            })
        })
    }
}

/// The assets of a running scene, as its scripts see them.
#[derive(Clone, Debug, Default)]
pub(crate) struct SceneAssets {
    pub(crate) all: Option<Arc<Addressed>>,
    pub(crate) loads: Rc<AssetLoads>,
    joined: Arc<Joined>,
    /// The tick at work, or the last one.
    tick: u64,
}

/// What a scene starts with, from the scene before and its own documents.
#[derive(Clone, Debug, Default)]
pub(crate) struct StartAssets {
    pub(crate) joined: Arc<Joined>,
    pub(crate) leaving: Arc<[Leaving]>,
}

impl SceneAssets {
    pub(crate) fn new(all: Option<Arc<Addressed>>, start: StartAssets) -> Self {
        let mut loads = AssetLoads::default();
        if let Some(all) = &all {
            loads.arrived(&start.leaving, all);
        }
        Self {
            all,
            loads: Rc::new(loads),
            joined: start.joined,
            tick: 0,
        }
    }

    /// What the next scene starts with. `objects` says whether any goes along.
    pub(crate) fn start_next(&self, objects: bool) -> StartAssets {
        StartAssets {
            joined: Arc::default(),
            leaving: self.loads.leaving(objects).into(),
        }
    }

    pub(crate) fn joined(&self) -> &Arc<Joined> {
        &self.joined
    }

    /// What the objects of the scene are told of it.
    pub(crate) fn for_session(&self) -> SessionAssets {
        SessionAssets {
            all: self.all.clone(),
            joined: Arc::clone(&self.joined),
            whole: RefCell::new(self.loads.whole()),
            held: RefCell::new(self.loads.content().cloned().collect()),
            brought: RefCell::default(),
        }
    }

    pub(crate) fn commit(&mut self, writes: Vec<AssetWrite>) {
        let all = self.all.as_deref();
        Rc::make_mut(&mut self.loads).commit(writes, all, self.tick);
    }

    /// Tick `next` comes: have what it tells the scripts of. Returns whether
    /// anything came in.
    pub(crate) fn plan(&mut self, next: u64) -> bool {
        self.tick = next;
        let due = self.loads.is_due(next);
        if due {
            Rc::make_mut(&mut self.loads).arrive(next);
        }
        due
    }

    /// The tick is committed: take what it brought, and let go what nothing
    /// uses. `waiting` gives the handles that scripts wait for, and `needed`
    /// the files that objects need. Returns whether a file went.
    pub(crate) fn settle(
        &mut self,
        session: Option<&SessionAssets>,
        waiting: impl FnOnce() -> BTreeSet<u64>,
        needed: impl FnOnce() -> AssetFiles,
    ) -> bool {
        let Some(all) = &self.all else { return false };
        let brought = session.map_or_else(Vec::new, |session| session.brought.take());
        if !brought.is_empty() {
            let loads = Rc::make_mut(&mut self.loads);
            for (key, content) in brought {
                loads.fetched(&key, content);
            }
        }
        if !self.loads.untold.is_empty() {
            Rc::make_mut(&mut self.loads).forget_lost(&waiting());
        }
        if !self.loads.fresh.is_empty() {
            Rc::make_mut(&mut self.loads).begin();
        }
        let mut went = false;
        if self.loads.looks(self.tick) {
            went = Rc::make_mut(&mut self.loads).let_go(&needed(), &*all.files());
        }
        if let Some(session) = session {
            session.follow(&self.loads);
        }
        went
    }
}

/// What the objects of a session know of the assets with an address.
#[derive(Debug, Default)]
pub(crate) struct SessionAssets {
    all: Option<Arc<Addressed>>,
    pub(crate) joined: Arc<Joined>,
    /// The keys of those in memory as a whole.
    whole: RefCell<BTreeSet<String>>,
    /// All that is in memory.
    held: RefCell<Vec<Arc<PartContent>>>,
    /// Those the tick at work read, as it placed a prefab of them.
    brought: RefCell<Vec<(String, Arc<PartContent>)>>,
}

impl SessionAssets {
    /// Know what is loaded now. What a tick that failed brought is dropped.
    pub(crate) fn follow(&self, loads: &AssetLoads) {
        if self.all.is_some() {
            self.whole.replace(loads.whole());
            self.held.replace(loads.content().cloned().collect());
            self.brought.take();
        }
    }

    /// Have the files of a prefab that is about to be placed. One that a
    /// script loaded or that a living object can place has them. A restored
    /// save, another player's spawn or a handle to an asset that went reads
    /// them here, in the tick.
    pub(crate) fn bring(&self, prefab: &str) -> Result<(), String> {
        let Some(all) = self.all.as_ref() else {
            return Ok(());
        };
        if !self.joined.prefabs.contains(prefab) {
            return Ok(());
        }
        let missing = {
            let (held, brought) = (self.held.borrow(), self.brought.borrow());
            let brought = brought.iter().map(|(_, content)| content);
            all.missing_for(prefab, held.iter().chain(brought))
        };
        let Some((key, asset)) = missing else {
            return Ok(());
        };
        let content = all.files().load(&asset.files)?;
        self.whole.borrow_mut().insert(key.to_owned());
        self.brought.borrow_mut().push((key.to_owned(), content));
        Ok(())
    }

    /// What this tick brought, and the meshes and clips with it.
    pub(crate) fn with_brought(
        &self,
        meshes: &CollisionMeshes,
        clips: &Arc<Clips>,
    ) -> (CollisionMeshes, Arc<Clips>) {
        let (mut meshes, mut clips) = (Arc::clone(meshes), Arc::clone(clips));
        for content in self.brought() {
            crate::part_assets::add(&content, &mut meshes, &mut clips);
        }
        (meshes, clips)
    }

    pub(crate) fn brought(&self) -> Vec<Arc<PartContent>> {
        let brought = self.brought.borrow();
        brought
            .iter()
            .map(|(_, content)| Arc::clone(content))
            .collect()
    }

    pub(crate) fn are_there(&self) -> bool {
        self.all.is_some()
    }

    /// What a component can name because it is loaded by address.
    pub(crate) fn loaded(&self) -> CarriedAssets {
        let mut loaded = CarriedAssets::default();
        if let Some(all) = &self.all {
            for key in self.whole.borrow().iter() {
                loaded.extend(&all.carried(key));
            }
        }
        loaded
    }

    /// Whether a material is in the game only by an address that is not
    /// loaded, and no object of `scene` names it. `given` are the materials
    /// that scripts gave to objects.
    pub(crate) fn waits_for<'a>(
        &self,
        material: &str,
        scene: &ComponentScene,
        mut given: impl Iterator<Item = &'a String>,
    ) -> bool {
        self.joined.materials.contains(material)
            && !self.loaded().materials.contains(material)
            && !given.any(|id| id == material)
            && !CarriedAssets::of_objects(scene)
                .materials
                .contains(material)
    }
}
