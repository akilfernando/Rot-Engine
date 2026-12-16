//! Opt-in exclusive elapsed Lua callback timings on the Play worker.

use crate::{lua_component, Engine};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const MAX_DETAIL: usize = 16_384;
const MAX_ROWS: usize = 32;
const MAX_OWNERS: usize = 4;

#[derive(Clone, Copy, Debug, Default)]
pub struct Totals {
    pub time: Duration,
    pub calls: u64,
    pub failed: u64,
}

impl Totals {
    fn add(&mut self, other: Self) {
        self.time = self.time.saturating_add(other.time);
        self.calls += other.calls;
        self.failed += other.failed;
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Callback {
    Start,
    Enable,
    Disable,
    Destroy,
    Update,
    Click,
    ValueChanged,
    Submit,
    CollisionEnter,
    CollisionExit,
    TriggerEnter,
    TriggerExit,
    AnimationEvent,
    NetMessage,
    ParticleHit,
    Listener,
    Coroutine,
    Initialize,
    LegacyUpdate,
    Command,
    LateUpdate,
    Call,
    Load,
}

impl Callback {
    pub fn name(self) -> &'static str {
        match self {
            Self::Start => "on_start",
            Self::Enable => "on_enable",
            Self::Disable => "on_disable",
            Self::Destroy => "on_destroy",
            Self::Update => "on_update",
            Self::Click => "on_click",
            Self::ValueChanged => "on_value_changed",
            Self::Submit => "on_submit",
            Self::CollisionEnter => "on_collision_enter",
            Self::CollisionExit => "on_collision_exit",
            Self::TriggerEnter => "on_trigger_enter",
            Self::TriggerExit => "on_trigger_exit",
            Self::AnimationEvent => "on_animation_event",
            Self::NetMessage => "on_net_message",
            Self::ParticleHit => "on_particle_hit",
            Self::Listener => "host.on",
            Self::Coroutine => "Coroutine Resume",
            Self::Initialize => "initialize",
            Self::LegacyUpdate => "update",
            Self::Command => "command",
            Self::LateUpdate => "on_late_update",
            Self::Call => "Script:call",
            Self::Load => "on_load",
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Source {
    pub id: String,
    pub origin: Option<String>,
    pub hash: Option<String>,
    pub line: Option<u32>,
}

impl Source {
    pub(super) fn new(id: &str, hash: Option<&str>, function: &mlua::Function) -> Self {
        let info = function.info();
        let origin = info.source.filter(|source| source.starts_with('@'));
        let hash =
            hash.filter(|_| origin.as_deref().and_then(|s| s.strip_prefix("@rot/")) == Some(id));
        Self {
            id: id.to_owned(),
            origin,
            hash: hash.map(str::to_owned),
            line: info
                .line_defined
                .and_then(|line| u32::try_from(line).ok())
                .filter(|line| *line > 0),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct Owner {
    pub binding_id: String,
    pub object_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct OwnerRow {
    pub owner: Owner,
    pub totals: Totals,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub source_id: String,
    pub origin: Option<String>,
    pub source_hash: Option<String>,
    pub line: Option<u32>,
    pub callback: Callback,
    pub event: Option<String>,
    pub totals: Totals,
    pub owners: Vec<OwnerRow>,
    pub other_owners: Totals,
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub totals: Totals,
    pub rows: Vec<Row>,
    pub other: Totals,
    pub detail_limited: bool,
    /// Each Play tick the operation ran, with its systems' spans.
    pub ticks: Vec<crate::system_profile::Tick>,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    source: Source,
    callback: Callback,
    event: Option<String>,
}

#[derive(Default)]
struct Group {
    totals: Totals,
    owners: Vec<OwnerRow>,
    other: Totals,
}

impl Group {
    fn retain_owner(&mut self, owner: &Owner, totals: Totals) {
        if self.owners.len() < MAX_OWNERS {
            self.owners.push(OwnerRow {
                owner: owner.clone(),
                totals,
            });
        } else {
            let (index, smallest) = self
                .owners
                .iter()
                .enumerate()
                .min_by_key(|(_, row)| row.totals.time)
                .expect("owners are full");
            if totals.time > smallest.totals.time {
                self.other.add(
                    std::mem::replace(
                        &mut self.owners[index],
                        OwnerRow {
                            owner: owner.clone(),
                            totals,
                        },
                    )
                    .totals,
                );
            } else {
                self.other.add(totals);
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct BatchOwner {
    pub source: Arc<Source>,
    pub group: usize,
    pub owner: Owner,
}

struct Interval {
    start: Instant,
    children: Duration,
}

#[derive(Default)]
struct Attempt {
    stack: Vec<Interval>,
    batch: Vec<Totals>,
    batch_index: Option<usize>,
    batch_groups: Vec<(Arc<Source>, Group)>,
    sparse: HashMap<(Key, Owner), Totals>,
    total: Totals,
    detail_limited: bool,
    project: Option<Rc<RefCell<crate::lua_modules::ProjectModules>>>,
    hashes: HashMap<String, String>,
    spans: crate::system_profile::Spans,
}

#[derive(Clone, Default)]
pub(super) struct Capture(Rc<RefCell<Attempt>>);

impl Attempt {
    fn push(&mut self, start: Instant) {
        self.stack.push(Interval {
            start,
            children: Duration::ZERO,
        });
    }

    fn pop(&mut self, end: Instant, failed: bool) -> Totals {
        let interval = self.stack.pop().expect("matching profiler callback");
        let elapsed = end.saturating_duration_since(interval.start);
        if let Some(parent) = self.stack.last_mut() {
            parent.children = parent.children.saturating_add(elapsed);
        }
        let totals = Totals {
            time: elapsed.saturating_sub(interval.children),
            calls: 1,
            failed: u64::from(failed),
        };
        self.total.add(totals);
        totals
    }

    fn end_batch(&mut self, now: Instant, failed: bool) {
        if let Some(index) = self.batch_index.take() {
            let totals = self.pop(now, failed);
            if let Some(row) = self.batch.get_mut(index) {
                row.add(totals);
            } else {
                self.detail_limited = true;
            }
        }
    }
}

impl Capture {
    fn begin(&self, project: &Rc<RefCell<crate::lua_modules::ProjectModules>>) {
        self.0.borrow_mut().project = Some(project.clone());
    }

    pub(super) fn with_spans(&self, f: impl FnOnce(&mut crate::system_profile::Spans)) {
        f(&mut self.0.borrow_mut().spans);
    }

    pub(super) fn source(
        &self,
        id: &str,
        known_hash: Option<&str>,
        function: &mlua::Function,
        scene: Option<&rot_scene::component_scene::ComponentScene>,
    ) -> Source {
        let mut source = Source::new(id, known_hash, function);
        let origin = source
            .origin
            .as_deref()
            .and_then(|origin| origin.strip_prefix('@'));
        let project = origin.filter(|path| path.starts_with("Assets/"));
        if let Some(path) = project {
            source.id = path.to_owned();
        }
        if source.hash.is_none() {
            let mut attempt = self.0.borrow_mut();
            if let Some(hash) = attempt.hashes.get(&source.id) {
                source.hash = Some(hash.clone());
            } else {
                let hash = if let Some(path) = project {
                    attempt.project.as_ref().and_then(|modules| {
                        modules
                            .borrow()
                            .files
                            .get(path)
                            .map(|file| crate::source_hash(&file.text))
                    })
                } else {
                    scene
                        .and_then(|scene| {
                            scene
                                .script_files
                                .get(id)
                                .map(|file| file.text.as_str())
                                .or_else(|| {
                                    scene.sources.get(id).map(|source| source.text.as_str())
                                })
                        })
                        .map(crate::source_hash)
                };
                if let Some(hash) = hash {
                    if attempt.hashes.len() < MAX_DETAIL {
                        attempt.hashes.insert(source.id.clone(), hash.clone());
                    }
                    source.hash = Some(hash);
                }
            }
        }
        source
    }
    pub(super) fn start_batch(&self, size: usize) {
        let mut attempt = self.0.borrow_mut();
        attempt
            .batch
            .resize(size.min(MAX_DETAIL), Totals::default());
        attempt.batch.fill(Totals::default());
    }

    pub(super) fn next_batch_slot(&self, index: usize) {
        let now = Instant::now();
        let mut attempt = self.0.borrow_mut();
        attempt.end_batch(now, false);
        attempt.push(now);
        attempt.batch_index = Some(index);
    }

    pub(super) fn finish_batch(&self, failed: bool, owners: &[BatchOwner]) {
        let mut attempt = self.0.borrow_mut();
        attempt.end_batch(Instant::now(), failed);
        // One dense slot per executed update, with source identity interned
        // once when this batch first participates in a capture.
        let Attempt {
            batch,
            batch_groups,
            ..
        } = &mut *attempt;
        for (owner, totals) in owners.iter().zip(batch.iter().copied()) {
            if owner.group == batch_groups.len() {
                batch_groups.push((owner.source.clone(), Group::default()));
            }
            if totals.calls != 0 {
                let group = &mut batch_groups[owner.group].1;
                group.totals.add(totals);
                group.retain_owner(&owner.owner, totals);
            }
        }
    }

    fn call<T, E>(
        &self,
        source: Source,
        owner: Owner,
        callback: Callback,
        event: Option<&str>,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        self.0.borrow_mut().push(Instant::now());
        let result = run();
        let end = Instant::now();
        let mut attempt = self.0.borrow_mut();
        let totals = attempt.pop(end, result.is_err());
        attempt.add_detail(
            Key {
                source,
                callback,
                event: event.map(str::to_owned),
            },
            owner,
            totals,
        );
        result
    }

    fn report(&self) -> Report {
        let mut attempt = self.0.borrow_mut();
        let mut groups: HashMap<Key, Group> = HashMap::new();
        for ((key, owner), totals) in attempt.sparse.drain() {
            let group = groups.entry(key).or_default();
            group.totals.add(totals);
            group.retain_owner(&owner, totals);
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.extend(
            attempt
                .batch_groups
                .drain(..)
                .filter_map(|(source, group)| {
                    (group.totals.calls != 0).then(|| {
                        (
                            Key {
                                source: (*source).clone(),
                                callback: Callback::Update,
                                event: None,
                            },
                            group,
                        )
                    })
                }),
        );
        groups.sort_unstable_by(|(a, x), (b, y)| {
            y.totals
                .time
                .cmp(&x.totals.time)
                .then_with(|| a.source.id.cmp(&b.source.id))
                .then_with(|| a.callback.cmp(&b.callback))
        });
        let mut other = attempt.total;
        let rows = groups
            .into_iter()
            .take(MAX_ROWS)
            .map(|(key, mut group)| {
                other.time = other.time.saturating_sub(group.totals.time);
                other.calls -= group.totals.calls;
                other.failed -= group.totals.failed;
                group.owners.sort_unstable_by(|a, b| {
                    b.totals
                        .time
                        .cmp(&a.totals.time)
                        .then_with(|| a.owner.object_id.cmp(&b.owner.object_id))
                });
                Row {
                    source_id: key.source.id,
                    origin: key.source.origin,
                    source_hash: key.source.hash,
                    line: key.source.line,
                    callback: key.callback,
                    event: key.event,
                    totals: group.totals,
                    owners: group.owners,
                    other_owners: group.other,
                }
            })
            .collect();
        let report = Report {
            totals: attempt.total,
            rows,
            other,
            detail_limited: attempt.detail_limited,
            ticks: std::mem::take(&mut attempt.spans.ticks),
        };
        attempt.spans = Default::default();
        attempt.total = Totals::default();
        attempt.detail_limited = false;
        attempt.project = None;
        attempt.hashes.clear();
        report
    }
}

impl Attempt {
    fn add_detail(&mut self, key: Key, owner: Owner, totals: Totals) {
        if self.sparse.len() < MAX_DETAIL || self.sparse.contains_key(&(key.clone(), owner.clone()))
        {
            self.sparse.entry((key, owner)).or_default().add(totals);
        } else {
            self.detail_limited = true;
        }
    }
}

pub(super) struct Binding<'a> {
    pub source: &'a str,
    pub hash: Option<&'a str>,
    pub id: &'a str,
    pub owner: Option<&'a str>,
}

impl Engine {
    /// Enable timing for one operation. Pair with finish on both success and error.
    pub fn begin_script_profile(&mut self) {
        debug_assert!(!self.script_profile_active);
        self.script_profile.begin(&self.project_modules);
        self.script_profile_active = true;
    }

    pub fn finish_script_profile(&mut self) -> Report {
        debug_assert!(self.script_profile_active);
        self.script_profile_active = false;
        self.script_profile.report()
    }

    pub(super) fn script_capture(&self) -> Option<&Capture> {
        self.script_profile_active.then_some(&self.script_profile)
    }

    pub(super) fn profile_explicit<T, E>(
        &self,
        binding: Binding<'_>,
        callback: Callback,
        function: &mlua::Function,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let Some(capture) = self.script_capture() else {
            return run();
        };
        capture.call(
            capture.source(binding.source, binding.hash, function, None),
            Owner {
                binding_id: binding.id.to_owned(),
                object_id: binding.owner.map(str::to_owned),
            },
            callback,
            None,
            run,
        )
    }

    pub(super) fn profile_callback<T, E>(
        &self,
        callback: Callback,
        function: &mlua::Function,
        hash: Option<&str>,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        if self.script_capture().is_none() {
            return run();
        }
        let Ok(snapshot) = lua_component::current_callback(&self.lua) else {
            return run();
        };
        let index = snapshot.active_slot_index();
        let meta = &snapshot.lookup.slots[index];
        let hash = hash.filter(|hash| !hash.is_empty()).or_else(|| {
            self.cache
                .get(&meta.source_id)
                .map(|cache| cache.hash.as_str())
        });
        snapshot.profile(index, callback, function, hash, None, run)
    }
}

impl lua_component::CallbackSnapshot {
    pub(super) fn profile_coroutine<T, E>(
        &self,
        slot: usize,
        source: Option<&Source>,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let Some(capture) = self.capture.as_ref() else {
            return run();
        };
        let meta = &self.lookup.slots[slot];
        let source = source.cloned().unwrap_or_else(|| Source {
            id: meta.source_id.clone(),
            origin: None,
            line: None,
            hash: None,
        });
        capture.call(
            source,
            Owner {
                binding_id: meta.component_id.clone(),
                object_id: Some(meta.owner_id.clone()),
            },
            Callback::Coroutine,
            None,
            run,
        )
    }

    pub(super) fn profile<T, E>(
        &self,
        slot: usize,
        callback: Callback,
        function: &mlua::Function,
        hash: Option<&str>,
        event: Option<&str>,
        run: impl FnOnce() -> Result<T, E>,
    ) -> Result<T, E> {
        let Some(capture) = self.capture.as_ref() else {
            return run();
        };
        let meta = &self.lookup.slots[slot];
        capture.call(
            capture.source(&meta.source_id, hash, function, Some(&self.lookup.scene)),
            Owner {
                binding_id: meta.component_id.clone(),
                object_id: Some(meta.owner_id.clone()),
            },
            callback,
            event,
            run,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_profile_nested_intervals_charge_each_instant_once() {
        let base = Instant::now();
        let at = |ms| base + Duration::from_millis(ms);
        let mut attempt = Attempt::default();
        attempt.push(at(0));
        attempt.push(at(1));
        attempt.push(at(2));
        let c = attempt.pop(at(5), true);
        let b = attempt.pop(at(8), false);
        let a = attempt.pop(at(10), false);
        assert_eq!(
            [a.time, b.time, c.time],
            [3, 4, 3].map(Duration::from_millis)
        );
        assert_eq!(attempt.total.time, Duration::from_millis(10));
        assert_eq!((attempt.total.calls, attempt.total.failed), (3, 1));
        assert!(attempt.stack.is_empty());
    }

    #[test]
    fn script_profile_aggregates_all_slots_and_keeps_late_slowest_owner() {
        let capture = Capture::default();
        let source = Arc::new(Source {
            id: "source".into(),
            origin: None,
            hash: None,
            line: None,
        });
        let owners: Vec<_> = (0..10_000)
            .map(|i| BatchOwner {
                source: source.clone(),
                group: 0,
                owner: Owner {
                    binding_id: format!("script-{i}"),
                    object_id: Some(format!("owner-{i}")),
                },
            })
            .collect();
        capture.start_batch(owners.len());
        {
            let mut attempt = capture.0.borrow_mut();
            for i in 0..owners.len() {
                let millis = if i == owners.len() - 1 { 3 } else { 1 };
                let totals = Totals {
                    time: Duration::from_millis(millis),
                    calls: 1,
                    failed: 0,
                };
                attempt.batch[i] = totals;
                attempt.total.add(totals);
            }
        }
        capture.finish_batch(false, &owners);
        let report = capture.report();
        assert_eq!(report.rows.len(), 1);
        let row = &report.rows[0];
        assert_eq!(
            (row.totals.calls, row.owners.len(), row.other_owners.calls),
            (10_000, 4, 9_996)
        );
        assert_eq!(row.owners[0].owner.object_id.as_deref(), Some("owner-9999"));
        assert_eq!(report.other.calls, 0);
        assert_eq!(capture.report().totals.calls, 0);
    }
}
