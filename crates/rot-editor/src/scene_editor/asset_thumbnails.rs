//! Visible asset preview demand, bounded worker, and egui texture residency.
mod render;
pub(in crate::scene_editor) use render::Pixels;
#[cfg(test)]
mod tests;

use super::model_placement::imported_material;
use eframe::egui;
use rot_app::{MeshMap, TextureMap};
use rot_assets::{AssetInfo, AssetKind, AssetStore, Mesh, ModelInfo, Texture, TextureRole};
use rot_scene::OpaqueMaterial;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
#[cfg(test)]
use {rot_assets::MaterialFile, rot_scene::MaterialSource};

const MAX_EDGE: u32 = 192;
const MAX_CACHE_ENTRIES: usize = 256;
const MAX_CACHE_BYTES: usize = 8 * 1024 * 1024;
const MAX_WAITING: usize = 16;
const MAX_READY: usize = 4;
const MAX_UPLOADS: usize = 2;

#[derive(Debug, PartialEq, Eq)]
struct Revision {
    source: String,
    interpretation: Interpretation,
    textures: Vec<(TextureRole, String, Option<String>)>,
}

#[derive(Debug, PartialEq, Eq)]
enum Interpretation {
    Mesh(Option<rot_assets::MeshNormalPolicy>),
    Texture(Option<TextureRole>),
    Model {
        omitted_vertex_colors: bool,
        /// Same-byte Reimport can turn a Lit reading into Unlit.
        unlit: Vec<bool>,
        /// Bit patterns: same-byte Reimport can add an emissive strength.
        emission_strength: Vec<u32>,
    },
    Material,
}

enum Source {
    Mesh,
    Texture,
    Model(Arc<ModelPreview>),
    Material(Arc<OpaqueMaterial>),
}

pub(super) struct Recipe {
    id: Arc<str>,
    revision: Arc<Revision>,
    source: Source,
}

struct ModelPreview {
    nodes: BTreeMap<String, rot_assets::ModelNode>,
    skins: Vec<rot_assets::ModelSkin>,
    materials: BTreeMap<String, OpaqueMaterial>,
}

impl Recipe {
    pub(super) fn asset(store: &AssetStore, info: &AssetInfo) -> Option<Self> {
        let (interpretation, source) = match info.kind {
            AssetKind::Mesh if store.mesh(&info.id).is_some() => {
                (Interpretation::Mesh(info.mesh_normal_policy), Source::Mesh)
            }
            AssetKind::Texture if store.texture(&info.id).is_some() => {
                (Interpretation::Texture(info.texture_role), Source::Texture)
            }
            _ => return None,
        };
        Some(Self::new(
            &info.id,
            info.hash.clone()?,
            interpretation,
            source,
            Vec::new(),
        ))
    }

    #[cfg(test)]
    pub(super) fn material(
        revisions: &TextureRevisions<'_>,
        file: &MaterialFile,
        previous: Option<&Self>,
    ) -> Option<Self> {
        Self::resolved_material(revisions, &file.id, &file.hash, previous, || {
            MaterialSource::read_json(&file.bytes)
                .ok()
                .map(MaterialSource::into_material)
        })
    }

    /// A material preview keyed by its effective hash: an instance's
    /// preview changes when its parent does.
    pub(super) fn resolved_material(
        revisions: &TextureRevisions<'_>,
        id: &str,
        hash: &str,
        previous: Option<&Self>,
        resolve: impl FnOnce() -> Option<rot_scene::OpaqueMaterial>,
    ) -> Option<Self> {
        let material = previous
            .filter(|recipe| recipe.revision.source == hash)
            .and_then(|recipe| match &recipe.source {
                Source::Material(material) => Some(Arc::clone(material)),
                _ => None,
            })
            .or_else(|| resolve().map(Arc::new))?;
        let textures = revisions.dependencies(std::iter::once(material.as_ref()));
        Some(Self::new(
            id,
            hash.to_owned(),
            Interpretation::Material,
            Source::Material(material),
            textures,
        ))
    }

    pub(super) fn model(
        revisions: &TextureRevisions<'_>,
        model: &ModelInfo,
        previous: Option<&Self>,
    ) -> Option<Self> {
        if !model.nodes.values().any(|node| node.mesh_id.is_some()) {
            return None;
        }
        let interpretation = Interpretation::Model {
            omitted_vertex_colors: model.omitted_vertex_colors(),
            unlit: model.materials.values().map(|m| m.unlit).collect(),
            emission_strength: model
                .materials
                .values()
                .map(|m| m.emission_strength.to_bits())
                .collect(),
        };
        let preview = previous
            .filter(|recipe| {
                recipe.revision.source == model.hash
                    && recipe.revision.interpretation == interpretation
            })
            .and_then(|recipe| match &recipe.source {
                Source::Model(model) => Some(Arc::clone(model)),
                _ => None,
            })
            .unwrap_or_else(|| {
                Arc::new(ModelPreview {
                    nodes: model.nodes.clone(),
                    skins: model.skins.clone(),
                    materials: model
                        .materials
                        .iter()
                        .map(|(name, material)| (name.clone(), imported_material(name, material)))
                        .collect(),
                })
            });
        let textures = revisions.dependencies(preview.materials.values());
        Some(Self::new(
            &model.id,
            model.hash.clone(),
            interpretation,
            Source::Model(preview),
            textures,
        ))
    }

    fn new(
        id: &str,
        source_hash: String,
        interpretation: Interpretation,
        source: Source,
        textures: Vec<(TextureRole, String, Option<String>)>,
    ) -> Self {
        Self {
            id: Arc::from(id),
            revision: Arc::new(Revision {
                source: source_hash,
                interpretation,
                textures,
            }),
            source,
        }
    }

    fn work(&self, key: Key, meshes: &MeshMap, textures: &TextureMap) -> Option<Work> {
        let source = match &self.source {
            Source::Mesh => WorkSource::Mesh(Arc::downgrade(meshes.get(key.id.as_ref())?)),
            Source::Texture => WorkSource::Texture(Arc::downgrade(textures.get(key.id.as_ref())?)),
            Source::Material(material) => WorkSource::Material(Arc::clone(material)),
            Source::Model(model) => {
                let meshes = model
                    .nodes
                    .values()
                    .filter_map(|node| {
                        let id = node.mesh_id.as_ref()?;
                        Some((id.clone(), Arc::downgrade(meshes.get(id)?)))
                    })
                    .collect();
                WorkSource::Model(Arc::clone(model), meshes)
            }
        };
        let textures = self
            .revision
            .textures
            .iter()
            .filter_map(|(_, id, revision)| {
                revision.as_ref()?;
                Some((id.clone(), Arc::downgrade(textures.get(id)?)))
            })
            .collect();
        Some(Work {
            key,
            source,
            textures,
        })
    }
}

pub(super) struct TextureRevisions<'a> {
    store: &'a AssetStore,
    embedded: HashMap<&'a str, &'a str>,
}

impl<'a> TextureRevisions<'a> {
    pub(super) fn new(store: &'a AssetStore) -> Self {
        // An embedded image has the revision of its accepted model bundle.
        // Index it once to avoid scanning all models for every texture link.
        let embedded = store
            .models()
            .flat_map(|model| {
                model.materials.values().flat_map(move |material| {
                    TextureRole::ALL.into_iter().filter_map(move |role| {
                        Some((material.texture(role)?, model.hash.as_str()))
                    })
                })
            })
            .collect();
        Self { store, embedded }
    }

    fn dependencies<'m>(
        &self,
        materials: impl IntoIterator<Item = &'m OpaqueMaterial>,
    ) -> Vec<(TextureRole, String, Option<String>)> {
        let identities: std::collections::BTreeSet<_> = materials
            .into_iter()
            .flat_map(render::material_textures)
            .collect();
        identities
            .into_iter()
            .map(|(role, id)| {
                let hash = self
                    .store
                    .texture(id)
                    .filter(|texture| texture.role == role)
                    .and_then(|_| {
                        self.store
                            .asset_info(id)
                            .and_then(|info| info.hash.as_deref())
                            .or_else(|| self.embedded.get(id).copied())
                    });
                (role, id.to_owned(), hash.map(str::to_owned))
            })
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Key {
    id: Arc<str>,
    revision: Arc<Revision>,
    edge: u32,
}

struct Work {
    key: Key,
    source: WorkSource,
    textures: BTreeMap<String, Weak<Texture>>,
}

enum WorkSource {
    Mesh(Weak<Mesh>),
    Texture(Weak<Texture>),
    Model(Arc<ModelPreview>, BTreeMap<String, Weak<Mesh>>),
    Material(Arc<OpaqueMaterial>),
}

struct Completed {
    key: Key,
    image: Option<egui::ColorImage>,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Work>,
    active: Option<(Key, Arc<AtomicBool>)>,
    ready: VecDeque<Completed>,
    shutdown: bool,
}

impl State {
    fn reconcile(&mut self, wants: &HashMap<&str, &Key>) {
        let wanted = |key: &Key| wants.get(key.id.as_ref()).copied() == Some(key);
        self.waiting.retain(|job| wanted(&job.key));
        self.ready.retain(|result| wanted(&result.key));
        if let Some((key, canceled)) = &self.active {
            if !wanted(key) {
                canceled.store(true, Ordering::Relaxed);
            }
        }
    }

    fn contains(&self, key: &Key) -> bool {
        self.waiting.iter().any(|job| job.key == *key)
            || self.ready.iter().any(|result| result.key == *key)
            || self.active.as_ref().is_some_and(|(active, canceled)| {
                *active == *key && !canceled.load(Ordering::Relaxed)
            })
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

struct Worker(Arc<Shared>);

impl Worker {
    fn spawn(ctx: &egui::Context) -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("rot-asset-thumbnails".into())
            .spawn(move || worker_loop(&worker, &ctx))
            .ok()?;
        Some(Self(shared))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap();
        state.reconcile(&HashMap::new());
        state.shutdown = true;
        self.0.changed.notify_one();
    }
}

fn worker_loop(shared: &Shared, ctx: &egui::Context) {
    loop {
        let (job, canceled) = {
            let mut state = shared
                .changed
                .wait_while(shared.state.lock().unwrap(), |state| {
                    !state.shutdown && (state.waiting.is_empty() || state.ready.len() >= MAX_READY)
                })
                .unwrap();
            if state.shutdown {
                return;
            }
            let job = state.waiting.pop_front().unwrap();
            let canceled = Arc::new(AtomicBool::new(false));
            state.active = Some((job.key.clone(), Arc::clone(&canceled)));
            (job, canceled)
        };
        let key = job.key.clone();
        let image = render::render(job, || canceled.load(Ordering::Relaxed));
        let mut state = shared.state.lock().unwrap();
        state.active = None;
        if !canceled.load(Ordering::Relaxed) {
            state.ready.push_back(Completed { key, image });
            drop(state);
            ctx.request_repaint();
        }
    }
}

struct Cached {
    key: Key,
    image: Option<(egui::TextureHandle, egui::Vec2)>,
    bytes: usize,
    touched: u64,
}

#[derive(Default)]
pub(super) struct Thumbnails {
    cache: HashMap<Arc<str>, Cached>,
    bytes: usize,
    clock: u64,
    worker: Option<Worker>,
    worker_unavailable: bool,
    project: Option<PathBuf>,
    pub(super) has_demand: bool,
}

impl Thumbnails {
    pub(super) fn refresh(&mut self, store: &AssetStore) {
        self.hide();
        if self.project.as_deref() != Some(store.root()) {
            self.cache.clear();
            self.bytes = 0;
            self.project = Some(store.root().to_path_buf());
        }
    }

    pub(super) fn hide(&mut self) {
        if std::mem::take(&mut self.has_demand) {
            if let Some(worker) = &self.worker {
                worker.0.state.lock().unwrap().reconcile(&HashMap::new());
                worker.0.changed.notify_one();
            }
        }
    }

    pub(super) fn begin(&mut self, size: f32, ctx: &egui::Context) -> Visible<'_> {
        // Pick buckets at device resolution without making every slider step a cache miss.
        let pixels = (size * ctx.pixels_per_point()).ceil() as u32;
        let edge = (pixels.div_ceil(16) * 16).clamp(16, MAX_EDGE);
        Visible {
            thumbnails: self,
            edge,
            wants: Vec::new(),
            uploads: 0,
            tiles: 0,
        }
    }

    fn insert(&mut self, ctx: &egui::Context, completed: Completed) {
        self.clock += 1;
        let id = Arc::clone(&completed.key.id);
        if let Some(previous) = self.cache.remove(&id) {
            self.bytes -= previous.bytes;
        }
        let bytes = completed
            .image
            .as_ref()
            .map_or(0, |image| image.pixels.len() * 4);
        while self.cache.len() >= MAX_CACHE_ENTRIES || self.bytes + bytes > MAX_CACHE_BYTES {
            let oldest = self
                .cache
                .values()
                .min_by_key(|entry| entry.touched)
                .unwrap();
            let oldest = Arc::clone(&oldest.key.id);
            self.bytes -= self.cache.remove(&oldest).unwrap().bytes;
        }
        let image = completed.image.map(|image| {
            let dimensions = egui::vec2(image.width() as f32, image.height() as f32);
            let handle = ctx.load_texture(
                format!("asset-thumb-{id}"),
                image,
                egui::TextureOptions::LINEAR,
            );
            (handle, dimensions / dimensions.max_elem())
        });
        self.bytes += bytes;
        self.cache.insert(
            id,
            Cached {
                key: completed.key,
                image,
                bytes,
                touched: self.clock,
            },
        );
    }
}

pub(super) struct Visible<'a> {
    thumbnails: &'a mut Thumbnails,
    edge: u32,
    wants: Vec<(Key, &'a Recipe)>,
    uploads: usize,
    tiles: usize,
}

impl<'a> Visible<'a> {
    pub(super) fn image(
        &mut self,
        ctx: &egui::Context,
        recipe: &'a Recipe,
    ) -> Option<(egui::TextureId, egui::Vec2)> {
        let id = &recipe.id;
        // A viewport larger than residency must not endlessly evict its own
        // thumbnails. Stop admitting tiles once their worst-case cost fills it.
        let max_tiles = MAX_CACHE_ENTRIES.min(MAX_CACHE_BYTES / (self.edge.pow(2) as usize * 4));
        if self.tiles >= max_tiles {
            return None;
        }
        self.tiles += 1;
        let cache = &mut self.thumbnails.cache;
        if let Some(cached) = cache.get_mut(id) {
            if cached.key.edge == self.edge && cached.key.revision == recipe.revision {
                self.thumbnails.clock += 1;
                cached.touched = self.thumbnails.clock;
                return cached
                    .image
                    .as_ref()
                    .map(|(handle, aspect)| (handle.id(), *aspect));
            }
        }
        let key = Key {
            id: Arc::clone(id),
            revision: Arc::clone(&recipe.revision),
            edge: self.edge,
        };
        if let Some(worker) = &self.thumbnails.worker {
            let mut state = worker.0.state.lock().unwrap();
            if let Some(index) = state.ready.iter().position(|result| result.key == key) {
                if self.uploads == MAX_UPLOADS {
                    ctx.request_repaint();
                } else {
                    let completed = state.ready.remove(index).unwrap();
                    drop(state);
                    self.uploads += 1;
                    self.thumbnails.insert(ctx, completed);
                    return self.thumbnails.cache[id]
                        .image
                        .as_ref()
                        .map(|(handle, aspect)| (handle.id(), *aspect));
                }
            }
        }
        self.wants.push((key, recipe));
        None
    }

    pub(super) fn finish(self, ctx: &egui::Context, meshes: &MeshMap, textures: &TextureMap) {
        let Self {
            thumbnails, wants, ..
        } = self;
        if wants.is_empty() {
            thumbnails.hide();
            return;
        }
        if thumbnails.worker.is_none() && !thumbnails.worker_unavailable {
            thumbnails.worker = Worker::spawn(ctx);
            thumbnails.worker_unavailable = thumbnails.worker.is_none();
        }
        let Some(worker) = &thumbnails.worker else {
            return;
        };
        thumbnails.has_demand = true;
        let latest: HashMap<_, _> = wants
            .iter()
            .map(|(key, _)| (key.id.as_ref(), key))
            .collect();
        let mut state = worker.0.state.lock().unwrap();
        state.reconcile(&latest);
        let remaining = MAX_WAITING - state.waiting.len();
        let pending: Vec<_> = wants
            .iter()
            .filter(|(key, _)| !state.contains(key))
            .take(remaining)
            .collect();
        drop(state);

        let jobs: Vec<_> = pending
            .into_iter()
            .filter_map(|(key, recipe)| recipe.work(key.clone(), meshes, textures))
            .collect();
        worker.0.state.lock().unwrap().waiting.extend(jobs);
        worker.0.changed.notify_one();
    }
}
