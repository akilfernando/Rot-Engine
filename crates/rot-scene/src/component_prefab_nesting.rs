//! Prefabs inside prefabs. A prefab file may link other prefabs exactly as a
//! scene does. Everything outside Prefab Mode uses the flat source resolved
//! here: each inner instance is refreshed against its current prefab, inner
//! first, and then the links are dropped.
use super::{ComponentSession, PrefabSource};
use crate::SceneError;
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[cfg(test)]
#[path = "component_prefab_nesting_tests.rs"]
mod tests;

/// Prefab links a chain may follow below its outermost prefab.
pub const MAX_PREFAB_NESTING: usize = 8;

/// Accepted project prefab files by asset ID, for resolving inner prefabs.
#[derive(Clone, Debug, Default)]
pub struct PrefabLibrary {
    files: BTreeMap<String, (String, Arc<[u8]>)>,
}

/// A prefab ready to materialize, with the hash its scene instances record.
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedPrefab {
    /// The flat source: inner instances refreshed, links dropped.
    pub source: PrefabSource,
    /// The file's hash for a prefab without inner prefabs. Otherwise the
    /// file's hash combined with the effective hashes of its inner prefabs.
    pub hash: String,
    /// Asset IDs of every prefab file read, this one included.
    pub files: BTreeSet<String>,
    /// Inner prefabs that are missing. Their saved objects stay as they are.
    pub warnings: Vec<String>,
}

impl PrefabLibrary {
    /// Add or replace one file. `name` is how messages name it.
    pub fn insert(&mut self, asset: impl Into<String>, name: impl Into<String>, bytes: Arc<[u8]>) {
        self.files.insert(asset.into(), (name.into(), bytes));
    }

    /// This library with one file replaced, as it will be after a save.
    pub fn with_file(&self, asset: &str, name: &str, bytes: Arc<[u8]>) -> Self {
        let mut library = self.clone();
        library.insert(asset, name, bytes);
        library
    }

    /// Forget one file, as when it is deleted.
    pub fn remove(&mut self, asset: &str) {
        self.files.remove(asset);
    }

    #[cfg(test)]
    pub(crate) fn files_for_tests(&self, asset: &str) -> Arc<[u8]> {
        Arc::clone(&self.files[asset].1)
    }

    pub fn contains(&self, asset: &str) -> bool {
        self.files.contains_key(asset)
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn resolve(&self, asset: &str) -> Result<ResolvedPrefab, SceneError> {
        Resolver::new(self)
            .file(asset, &mut Vec::new())?
            .map(Entry::public)
            .ok_or_else(|| SceneError::Invalid(format!("Prefab asset {asset:?} is unavailable.")))
    }

    /// Resolve several prefabs, reading each shared inner prefab once.
    pub fn resolve_many<'a>(
        &self,
        assets: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<&'a str, Result<ResolvedPrefab, SceneError>> {
        let resolver = Resolver::new(self);
        assets
            .into_iter()
            .map(|asset| {
                let resolved = resolver.file(asset, &mut Vec::new()).and_then(|entry| {
                    entry.map(Entry::public).ok_or_else(|| {
                        SceneError::Invalid(format!("Prefab asset {asset:?} is unavailable."))
                    })
                });
                (asset, resolved)
            })
            .collect()
    }

    /// Refresh the inner instances of `asset`'s open document and keep their
    /// links, for Prefab Mode. Returns warnings for missing inner prefabs.
    pub fn refresh_links(
        &self,
        asset: &str,
        document: PrefabSource,
    ) -> Result<(PrefabSource, Vec<String>), SceneError> {
        let resolver = Resolver::new(self);
        let mut stack = vec![asset.to_owned()];
        let mut entry = resolver.links(document, String::new(), &mut stack)?;
        entry.warnings.append(&mut entry.dropped);
        Ok((entry.source, entry.warnings))
    }

    /// Refuse placing `inner` inside `outer` when that would make a cycle
    /// or nest deeper than the limit.
    pub fn check_nesting(&self, outer: &str, inner: &str) -> Result<(), SceneError> {
        let resolver = Resolver::new(self);
        let mut stack = vec![outer.to_owned()];
        resolver.file(inner, &mut stack).map(|_| ())
    }

    /// Refuse saving `asset` as `bytes` when a prefab that contains it, or
    /// a Prefab Variant of it, would make a cycle, nest deeper than the
    /// limit or no longer follow it (a removed object it overrides). The
    /// refusal names that outer prefab. Prefabs that did not resolve before
    /// are left alone.
    pub fn check_save(&self, asset: &str, bytes: Arc<[u8]>) -> Result<(), SceneError> {
        self.check_saves(&[(asset, bytes)])
    }

    /// [`Self::check_save`] for files saved together.
    pub(super) fn check_saves(&self, edited: &[(&str, Arc<[u8]>)]) -> Result<(), SceneError> {
        let before = Resolver::new(self);
        let outers: Vec<(&str, Vec<String>)> = self
            .files
            .keys()
            .map(String::as_str)
            .filter_map(|outer| {
                let entry = before.file(outer, &mut Vec::new()).ok()??;
                edited
                    .iter()
                    .any(|(asset, _)| *asset != outer && entry.files.contains(*asset))
                    .then_some((outer, entry.warnings))
            })
            .collect();
        if outers.is_empty() {
            return Ok(());
        }
        let mut after = self.clone();
        for (asset, bytes) in edited {
            after.insert(*asset, self.name(asset), Arc::clone(bytes));
        }
        let resolver = Resolver::new(&after);
        for (outer, warnings) in outers {
            let detail = match resolver.file(outer, &mut Vec::new()) {
                Err(SceneError::Invalid(detail)) => detail,
                Err(other) => other.to_string(),
                Ok(entry) => match entry.and_then(|entry| {
                    entry
                        .warnings
                        .into_iter()
                        .find(|warning| !warnings.contains(warning))
                }) {
                    Some(warning) => warning,
                    None => continue,
                },
            };
            return Err(SceneError::Invalid(format!(
                "Not saved: {} would break. {detail}",
                self.name(outer)
            )));
        }
        Ok(())
    }

    /// The other prefabs that hold `asset`, directly or inside another one.
    /// A Prefab Variant holds its base.
    pub fn users(&self, asset: &str) -> BTreeSet<String> {
        let links: BTreeMap<&str, BTreeSet<String>> = self
            .files
            .iter()
            .filter_map(|(outer, (_, bytes))| {
                let file = PrefabSource::read_json(bytes).ok()?;
                let inner = file.scene().prefabs.values().map(|link| link.asset.clone());
                Some((outer.as_str(), inner.collect()))
            })
            .collect();
        let mut users = BTreeSet::new();
        let mut next = vec![asset.to_owned()];
        while let Some(inner) = next.pop() {
            for (outer, held) in &links {
                if held.contains(&inner) && *outer != asset && users.insert((*outer).to_owned()) {
                    next.push((*outer).to_owned());
                }
            }
        }
        users
    }

    pub(super) fn bytes(&self, asset: &str) -> Option<&Arc<[u8]>> {
        self.files.get(asset).map(|(_, bytes)| bytes)
    }

    pub(super) fn name<'a>(&'a self, asset: &'a str) -> &'a str {
        self.files
            .get(asset)
            .map_or(asset, |(name, _)| name.as_str())
    }
}

#[derive(Clone)]
struct Entry {
    source: PrefabSource,
    hash: String,
    height: usize,
    files: BTreeSet<String>,
    warnings: Vec<String>,
    /// Changed fields a base no longer has, dropped. Unlike `warnings`,
    /// they do not stop a base from being saved.
    dropped: Vec<String>,
}

impl Entry {
    fn public(mut self) -> ResolvedPrefab {
        self.warnings.append(&mut self.dropped);
        ResolvedPrefab {
            source: self.source,
            hash: self.hash,
            files: self.files,
            warnings: self.warnings,
        }
    }
}

struct Resolver<'a> {
    library: &'a PrefabLibrary,
    done: RefCell<BTreeMap<String, Option<Entry>>>,
}

fn file_hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl<'a> Resolver<'a> {
    fn new(library: &'a PrefabLibrary) -> Self {
        Self {
            library,
            done: RefCell::default(),
        }
    }

    fn chain(&self, stack: &[String], last: &str) -> String {
        stack
            .iter()
            .map(String::as_str)
            .chain([last])
            .map(|asset| self.library.name(asset))
            .collect::<Vec<_>>()
            .join(" → ")
    }

    /// `None` when the library has no such file.
    fn file(&self, asset: &str, stack: &mut Vec<String>) -> Result<Option<Entry>, SceneError> {
        if let Some(start) = stack.iter().position(|outer| outer == asset) {
            return Err(SceneError::Invalid(format!(
                "A prefab cannot contain itself: {}.",
                self.chain(&stack[start..], asset)
            )));
        }
        let cached = self.done.borrow().get(asset).cloned();
        let entry = match cached {
            Some(entry) => entry,
            None => {
                let Some((name, bytes)) = self.library.files.get(asset) else {
                    self.done.borrow_mut().insert(asset.to_owned(), None);
                    return Ok(None);
                };
                let document = PrefabSource::read_json(bytes)
                    .map_err(|error| SceneError::Invalid(format!("Prefab {name}: {error}")))?;
                stack.push(asset.to_owned());
                let entry = self.links(document, file_hash(bytes), stack);
                stack.pop();
                let mut entry = entry?;
                entry.files.insert(asset.to_owned());
                entry.source = entry.source.without_links();
                self.done
                    .borrow_mut()
                    .insert(asset.to_owned(), Some(entry.clone()));
                Some(entry)
            }
        };
        if let Some(entry) = &entry {
            if stack.len() + entry.height > MAX_PREFAB_NESTING {
                return Err(SceneError::Invalid(format!(
                    "Prefabs can nest {MAX_PREFAB_NESTING} deep: {}.",
                    self.chain(stack, asset)
                )));
            }
        }
        Ok(entry)
    }

    /// Refresh each inner instance of a document. The links stay; the
    /// effective hash combines `file_hash` with each inner prefab's hash.
    fn links(
        &self,
        document: PrefabSource,
        file_hash: String,
        stack: &mut Vec<String>,
    ) -> Result<Entry, SceneError> {
        if document.scene().prefabs.is_empty() {
            return Ok(Entry {
                source: document,
                hash: file_hash,
                height: 0,
                files: BTreeSet::new(),
                warnings: Vec::new(),
                dropped: Vec::new(),
            });
        }
        let outer = stack.last().cloned().unwrap_or_default();
        let mut digest = Sha256::new();
        digest.update(b"rot-nested-prefab\n");
        digest.update(file_hash.as_bytes());
        let mut inner = BTreeMap::new();
        let mut height = 0;
        let mut files = BTreeSet::new();
        let mut warnings = Vec::new();
        let mut dropped = Vec::new();
        for (root, link) in &document.scene().prefabs {
            if !inner.contains_key(link.asset.as_str()) {
                let entry = self.file(&link.asset, stack)?;
                match &entry {
                    Some(entry) => {
                        height = height.max(entry.height + 1);
                        files.extend(entry.files.iter().cloned());
                        warnings.extend(entry.warnings.iter().cloned());
                        dropped.extend(entry.dropped.iter().cloned());
                    }
                    None => warnings.push(format!(
                        "{} contains the missing prefab {}. Its saved objects stay as they are.",
                        self.library.name(&outer),
                        link.asset
                    )),
                }
                inner.insert(link.asset.as_str(), entry);
            }
            let hash = inner[link.asset.as_str()]
                .as_ref()
                .map_or("missing", |entry| entry.hash.as_str());
            digest.update(format!("{root} {} {hash}\n", link.asset).as_bytes());
        }
        // Each inner prefab refreshes on its own: one that no longer fits
        // what this file saved (a removed object it overrides) keeps the
        // saved objects with a warning, as a missing one does.
        let mut draft = ComponentSession::prefab_draft(document.clone());
        for (asset, entry) in &inner {
            let Some(entry) = entry else {
                continue;
            };
            let refreshed = draft.refresh_resolved_prefabs(|other| {
                (other == *asset).then_some((entry.hash.as_str(), &entry.source))
            });
            if let Err(error) = refreshed {
                let detail = match error {
                    SceneError::Invalid(detail) => detail,
                    other => other.to_string(),
                };
                warnings.push(format!(
                    "{} no longer follows {}: {detail} Its saved objects stay as they are.",
                    self.library.name(&outer),
                    self.library.name(asset)
                ));
            }
        }
        let name = self.library.name(&outer);
        dropped.extend(
            draft
                .take_prefab_drops()
                .into_iter()
                .map(|message| format!("{name}: {message}")),
        );
        let source = if draft.revision() == 0 {
            document
        } else {
            PrefabSource::from_shared_document(Arc::new(draft.into_scene()))?
        };
        Ok(Entry {
            source,
            hash: format!("{:x}", digest.finalize()),
            height,
            files,
            warnings,
            dropped,
        })
    }
}
