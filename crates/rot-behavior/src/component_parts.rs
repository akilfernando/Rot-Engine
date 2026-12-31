//! World Parts at run time: which parts are in the game, on which tick one
//! comes or goes, and what a save knows of their objects.
//!
//! Every decision reads what the last tick committed, never a clock. A part
//! that comes within its Load Distance is made ready on another thread and
//! placed [`ARRIVAL_TICKS`] later in one tick, between the scripts' updates
//! of that tick and the next, so scripts see all of it or nothing. One the
//! camera is already inside is placed at once. At most one waiting part is
//! placed in a tick, and one leaves in a tick that places none, so that the
//! work of a tick has a limit.
use std::collections::BTreeSet;

use super::*;
use crate::asset_loads::AssetLoads;
use crate::lua_component::save_objects;
use crate::lua_save::ObjectLoad;
use crate::part_assets::{HeldAssets, PartContent};
use crate::part_ledger::PlacedPart;
use crate::physics_mesh::CookedShapes;
use crate::world_part_job::{begin, Job, Order, Prepared};
use rot_scene::component_scene::{
    scene_part_key, CameraView, ComponentInstance, ObjectNode, RuntimePrefabInstance,
};
use rot_scene::world_part::{world_part_root, WorldPart, ARRIVAL_TICKS};

/// Where a World Part's scene is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldPartState {
    /// Not in the game.
    Away,
    /// Being made ready, to be placed on this tick at the latest.
    Coming {
        tick: u64,
    },
    Placed,
    /// It could not be placed; tried again after it has been out of reach.
    Failed,
}

#[derive(Clone, Debug)]
enum Stage {
    Away,
    Coming {
        tick: u64,
        job: Arc<Job>,
    },
    /// With what the host holds for it.
    Placed(Option<Arc<PartContent>>),
    Failed,
}

impl Stage {
    fn state(&self) -> WorldPartState {
        match self {
            Self::Away => WorldPartState::Away,
            Self::Coming { tick, .. } => WorldPartState::Coming { tick: *tick },
            Self::Placed(_) => WorldPartState::Placed,
            Self::Failed => WorldPartState::Failed,
        }
    }
}

#[derive(Clone, Debug)]
struct Part {
    component: String,
    owner: usize,
    slot: usize,
    stage: Stage,
}

/// The World Parts of a scene and what the tick at work does to them.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorldParts {
    parts: Vec<Part>,
    due: Option<Rc<Due>>,
    pub(super) held: HeldAssets,
    /// Parts that were in the game when their World Part left it.
    lost: Vec<String>,
}

impl WorldParts {
    /// No part, and what of the meshes and clips came from the scene before.
    pub(super) fn holding(held: HeldAssets) -> Self {
        Self {
            held,
            ..Self::default()
        }
    }

    /// What the host read for each part that is in the game.
    fn content(&self) -> impl Iterator<Item = &Arc<PartContent>> {
        self.parts.iter().filter_map(|part| match &part.stage {
            Stage::Placed(content) => content.as_ref(),
            _ => None,
        })
    }
}

/// What one tick places and takes away. Parts are named by their World
/// Part's component ID, as the tick changes the scene they are found in.
#[derive(Default)]
pub(super) struct Due {
    arrivals: Vec<Arrival>,
    leaving: Vec<String>,
    /// Objects that stay when their part leaves.
    kept: Vec<String>,
    /// The components that go with the leaving parts.
    gone: Vec<String>,
    /// Parts to begin making ready.
    begin: Vec<String>,
    /// Parts that went out of reach before they were placed.
    forget: Vec<String>,
    failed: RefCell<Vec<(String, String)>>,
    /// Of the arrivals, those that the population could not take.
    refused: RefCell<Refused>,
    /// What the saves of the arrivals' objects hold for the scripts, and
    /// what of those saves could not be used.
    loads: RefCell<Vec<(String, ObjectLoad)>>,
    notes: RefCell<Vec<String>>,
}

/// Parts by the ID of their root, and why each was left out.
pub(super) type Refused = Vec<(String, String)>;

struct Arrival {
    placed: PlacedPart,
    instance: RefCell<Option<RuntimePrefabInstance>>,
    cooked: Arc<CookedShapes>,
    content: Option<Arc<PartContent>>,
}

impl std::fmt::Debug for Due {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Due({} in, {} out)",
            self.arrivals.len(),
            self.leaving.len()
        )
    }
}

impl Due {
    fn is_empty(&self) -> bool {
        self.moves_nothing()
            && self.begin.is_empty()
            && self.forget.is_empty()
            && self.failed.borrow().is_empty()
    }

    fn moves_nothing(&self) -> bool {
        self.arrivals.is_empty() && self.leaving.is_empty()
    }

    /// Queue what comes and goes with the scripts' own changes, so that the
    /// scripts of a leaving part hear of it.
    pub(super) fn queue(&self, topology: &mut TopologyEdits) {
        for component in &self.leaving {
            topology.take_part_away(&world_part_root(component));
        }
        topology.keep_at_top(&self.kept);
        for arrival in &self.arrivals {
            if let Some(instance) = arrival.instance.borrow_mut().take() {
                topology.place_part(instance);
            }
        }
    }

    /// Put the objects that come as the last saves have them. Called when
    /// all scripts of the tick have run, as one may restore a save.
    pub(super) fn put_back(
        &self,
        topology: &mut TopologyEdits,
        session: &ObjectSession,
        world: &ComponentWorld,
    ) {
        for arrival in &self.arrivals {
            let component = &arrival.placed.component;
            let records = session.parts.remembered(component);
            if records.is_empty() {
                continue;
            }
            let root = world_part_root(component);
            let change = |objects: &mut _| save_objects::put_back(&records, objects);
            let Some((mut loads, spawns)) = topology.change_part(&root, change) else {
                continue;
            };
            for spawn in spawns {
                // One that was kept when the part left is still here.
                if world.object_indices.contains_key(&spawn.id) {
                    continue;
                }
                match spawn.queue(topology, session) {
                    Ok(load) => {
                        topology.goes_with_part(&root);
                        loads.extend(load);
                    }
                    Err(problem) => self.notes.borrow_mut().push(problem),
                }
            }
            let loads = loads.into_iter().map(|load| (component.clone(), load));
            self.loads.borrow_mut().extend(loads);
        }
    }

    /// The population could not take these: the tick goes on without.
    pub(super) fn refuse(&self, refused: Refused) {
        self.refused.replace(refused);
    }

    /// The components of the parts that leave. What is kept of them by ID
    /// must not wait for the part's next visit.
    pub(super) fn gone(&self) -> &[String] {
        &self.gone
    }

    /// Collision shapes made ready with the parts.
    pub(super) fn cooked(&self) -> impl Iterator<Item = &CookedShapes> {
        self.arrivals.iter().map(|arrival| &*arrival.cooked)
    }
}

/// Build a population with the World Parts' scenes that `changes` bring.
/// When it cannot take them all it takes those it can, in their order, and
/// says why each other one is left out. A fault that is there without any
/// part is not theirs.
pub(super) fn with_parts_that_fit<T, E: Clone>(
    engine: &mut Engine,
    (topology, enabled): (TopologyEdits, E),
    mut build: impl FnMut(&mut Engine, (TopologyEdits, E)) -> Result<T, Diagnostic>,
) -> Result<(T, Refused), Diagnostic> {
    let roots = topology.part_roots();
    if roots.is_empty() {
        return Ok((build(engine, (topology, enabled))?, Refused::new()));
    }
    // Each try has the instructions the first one had.
    let ticks = engine.tick_count.get();
    let mut attempt = |taken: &[String]| {
        engine.tick_count.set(ticks);
        let built = build(engine, (topology.with_parts(taken), enabled.clone()));
        if built.is_err() {
            engine.forget_failure(ticks);
        }
        built
    };
    let failed = |error: Diagnostic| match error.code {
        DiagnosticCode::Cancelled => Err(error),
        _ => Ok(error.message),
    };
    let mut message = match attempt(&roots) {
        Ok(built) => return Ok((built, Refused::new())),
        Err(error) => failed(error)?,
    };
    let mut best = attempt(&[])?;
    let (mut taken, mut refused) = (Vec::new(), Refused::new());
    // Groups still to try, the next one last. The first is known to fail.
    let mut waiting = vec![(roots, true)];
    while let Some((mut group, fails)) = waiting.pop() {
        if !fails {
            let trial = [&taken[..], &group[..]].concat();
            match attempt(&trial) {
                Ok(built) => {
                    (best, taken) = (built, trial);
                    continue;
                }
                Err(error) => message = failed(error)?,
            }
        }
        if group.len() == 1 {
            refused.extend(group.pop().map(|root| (root, message.clone())));
        } else {
            let rest = group.split_off(group.len() / 2);
            waiting.extend([(rest, false), (group, false)]);
        }
    }
    Ok((best, refused))
}

impl WorldParts {
    /// Follow a changed scene: its World Parts in scene order, each as far
    /// as it was.
    pub(super) fn sync(&mut self, scene: &ComponentScene) {
        let mut before: HashMap<String, Stage> = std::mem::take(&mut self.parts)
            .into_iter()
            .map(|part| (part.component, part.stage))
            .collect();
        for (owner, object) in scene.objects.iter().enumerate() {
            for (slot, component) in object.components.iter().enumerate() {
                if matches!(component.kind, Component::WorldPart(_)) {
                    self.parts.push(Part {
                        component: component.id.clone(),
                        owner,
                        slot,
                        stage: before.remove(&component.id).unwrap_or(Stage::Away),
                    });
                }
            }
        }
        let placed = before
            .into_iter()
            .filter(|(_, stage)| matches!(stage, Stage::Placed(_)));
        self.lost.extend(placed.map(|(component, _)| component));
    }

    /// What the tick at work changes; `None` when it changes no objects.
    pub(super) fn due(&self) -> Option<&Rc<Due>> {
        self.due.as_ref().filter(|due| !due.moves_nothing())
    }

    fn row(&self, component: &str) -> Option<usize> {
        self.parts
            .iter()
            .position(|part| part.component == component)
    }

    fn set(&mut self, component: &str, stage: Stage) {
        if let Some(row) = self.row(component) {
            self.parts[row].stage = stage;
        }
    }
}

/// Rows of [`WorldParts`] by what a tick does with them.
#[derive(Default)]
struct PartPlan {
    now: Vec<usize>,
    begin: Vec<usize>,
    forget: Vec<usize>,
    leaving: Vec<usize>,
}

impl ComponentWorld {
    fn world_part(&self, row: usize) -> (&ObjectNode, &ComponentInstance, &WorldPart) {
        let part = &self.parts.parts[row];
        let object = &self.scene.objects[part.owner];
        let component = &object.components[part.slot];
        let Component::WorldPart(settings) = &component.kind else {
            unreachable!("synced with the scene");
        };
        (object, component, settings)
    }

    /// Have the meshes and clips of the parts `due` brings, as the tick that
    /// places them reads both.
    fn take_in(&mut self, due: &Due) {
        for content in due.arrivals.iter().filter_map(|part| part.content.as_ref()) {
            let (meshes, clips) = (&mut self.collision_meshes, &mut self.clips);
            self.parts.held.take_in(content, meshes, clips);
        }
        self.share_meshes();
    }

    /// Drop the meshes and clips that nothing in the game uses any more.
    pub(super) fn let_go(&mut self, loads: &AssetLoads) {
        let mut held = std::mem::take(&mut self.parts.held);
        let (meshes, clips) = (&mut self.collision_meshes, &mut self.clips);
        let content = self.parts.content().chain(loads.content());
        held.let_go(content, &self.scene, meshes, clips);
        self.parts.held = held;
        self.share_meshes();
    }

    fn share_meshes(&self) {
        if let Some(session) = self.part_session() {
            session.meshes.replace(Arc::clone(&self.collision_meshes));
        }
    }

    pub(super) fn part_session(&self) -> Option<Rc<ObjectSession>> {
        let modules = self.modules.as_ref()?.borrow();
        Some(Rc::clone(&modules.lookup.session))
    }

    /// Where the active camera stands. Before a frame was drawn that is
    /// where what it follows stands, else its own object.
    fn camera_place(&self, draw: &rot_scene::SceneDrawFrame, at_start: bool) -> Option<DVec3> {
        let place = |id: &str| {
            let row = *self.object_indices.get(id)?;
            Some(self.world_matrices[row].w_axis.truncate())
        };
        let camera = draw.active_camera();
        let object = || camera.and_then(|camera| place(&camera.object_id));
        let eye = draw
            .camera_pose()
            .map(|pose| DVec3::from_array(pose.eye.map(f64::from)));
        if !at_start {
            return eye.or_else(object);
        }
        let view = camera.and_then(|camera| {
            let row = *self.object_indices.get(&camera.object_id)?;
            let mut parts = self.scene.objects[row].components.iter();
            parts.find_map(|part| match &part.kind {
                Component::Camera { view, .. } if part.id == camera.component_id => Some(view),
                _ => None,
            })
        });
        let followed = view.and_then(|view| view.followed_target().or(view.follow_2d_target()));
        let orbits = matches!(view, Some(CameraView::Orbit(_)));
        followed
            .and_then(place)
            .or(eye.filter(|_| orbits))
            .or_else(object)
            .or(eye)
    }

    /// Decide what tick `next` does. At the start all that is near is
    /// placed at once.
    fn plan_parts(&self, draw: &rot_scene::SceneDrawFrame, next: u64, at_start: bool) -> PartPlan {
        let mut plan = PartPlan::default();
        let camera = self.camera_place(draw, at_start);
        let mut waiting: Option<(u64, usize)> = None;
        let mut beyond = None;
        for (row, part) in self.parts.parts.iter().enumerate() {
            let (_, component, settings) = self.world_part(row);
            let on = component.enabled
                && self.hierarchy.effectively_enabled[part.owner]
                && settings.scene.is_some();
            let distance = if on {
                let from = settings.from.as_ref();
                let from = from.and_then(|id| self.object_indices.get(id));
                let from = from
                    .map(|&row| self.world_matrices[row].w_axis.truncate())
                    .or(camera);
                // With nothing to measure from, all stays as it is.
                let Some(from) = from else { continue };
                settings.distance(&self.world_matrices[part.owner], from)
            } else {
                f64::INFINITY
            };
            let near = distance <= f64::from(settings.load_distance);
            let far = distance > f64::from(settings.unload_distance);
            match &part.stage {
                Stage::Away if near && (at_start || distance == 0.0) => plan.now.push(row),
                Stage::Away if near => plan.begin.push(row),
                Stage::Coming { .. } | Stage::Failed if far => plan.forget.push(row),
                Stage::Coming { .. } if distance == 0.0 => plan.now.push(row),
                Stage::Coming { tick, .. } if next >= *tick => {
                    let this = (*tick, row);
                    waiting = Some(waiting.map_or(this, |first| first.min(this)));
                }
                Stage::Placed(_) if !on => plan.leaving.push(row),
                Stage::Placed(_) if far => beyond = beyond.or(Some(row)),
                Stage::Away | Stage::Coming { .. } | Stage::Placed(_) | Stage::Failed => {}
            }
        }
        if plan.now.is_empty() {
            plan.now.extend(waiting.map(|(_, row)| row));
        }
        if plan.now.is_empty() && plan.leaving.is_empty() {
            plan.leaving.extend(beyond);
        }
        plan
    }

    fn part_order(&self, row: usize, engine: &Engine) -> Result<Order, String> {
        let part = &self.parts.parts[row];
        let (object, component, settings) = self.world_part(row);
        let asset = scene_part_key(settings.scene.as_deref().unwrap_or_default());
        let prefab = self.scene.runtime_prefabs.get(&asset);
        Ok(Order {
            prefab: prefab.ok_or("the scene is not in this game")?.clone(),
            asset,
            root: world_part_root(&component.id),
            owner: object.id.clone(),
            world: self.world_matrices[part.owner],
            rotation: self.world_rotations[part.owner],
            meshes: Arc::clone(&self.collision_meshes),
            scene: settings.scene.clone().unwrap_or_default(),
            assets: engine.part_assets.clone(),
            #[cfg(test)]
            delay: engine.part_delay,
        })
    }

    /// Turn a plan into what the tick queues, waiting for the parts it
    /// needs that are not ready.
    fn due_parts(&self, plan: PartPlan, engine: &Engine, marked: &BTreeSet<String>) -> Due {
        let id = |row: usize| self.parts.parts[row].component.clone();
        let mut due = Due {
            begin: plan.begin.into_iter().map(id).collect(),
            forget: plan.forget.into_iter().map(id).collect(),
            ..Due::default()
        };
        let mut jobs = Vec::new();
        for row in plan.now {
            let job = match &self.parts.parts[row].stage {
                Stage::Coming { job, .. } => Ok(Arc::clone(job)),
                _ => self.part_order(row, engine).map(Job::new),
            };
            match job {
                Ok(job) => jobs.push((id(row), job)),
                Err(message) => due.failed.get_mut().push((id(row), message)),
            }
        }
        if jobs.len() > 1 {
            begin(jobs.iter().map(|(_, job)| Arc::clone(job)).collect());
        }
        for (component, job) in jobs {
            match job.finish() {
                Ok(made) => due.arrivals.push(self.arrival(component, made)),
                Err(message) => due.failed.get_mut().push((component, message)),
            }
        }
        for row in plan.leaving {
            let kept = self.kept_in(&id(row), marked);
            self.gone_with(&id(row), &kept, &mut due.gone);
            due.kept.extend(kept);
            due.leaving.push(id(row));
        }
        due
    }

    fn arrival(&self, component: String, made: Prepared) -> Arrival {
        let mut instance = made.instance;
        // An object that was kept when the part last left is still here, so
        // the part comes without it and what is below it.
        let mut here: HashSet<String> = instance
            .objects
            .iter()
            .filter(|object| self.object_indices.contains_key(&object.id))
            .map(|object| object.id.clone())
            .collect();
        let mut found = 0;
        while found != here.len() {
            found = here.len();
            for object in &instance.objects {
                if object.parent.as_ref().is_some_and(|id| here.contains(id)) {
                    here.insert(object.id.clone());
                }
            }
        }
        if !here.is_empty() {
            instance.objects.retain(|object| !here.contains(&object.id));
        }
        Arrival {
            placed: PlacedPart::new(component, &instance.objects),
            instance: RefCell::new(Some(instance)),
            cooked: made.cooked,
            content: made.content,
        }
    }

    /// The components below a part's root that are not below a kept object.
    fn gone_with(&self, component: &str, kept: &[String], gone: &mut Vec<String>) {
        let Some(&root) = self.object_indices.get(&world_part_root(component)) else {
            return;
        };
        let mut goes = vec![false; self.scene.objects.len()];
        for &row in &self.hierarchy.order {
            let object = &self.scene.objects[row];
            goes[row] = row == root
                || self.hierarchy.parents[row].is_some_and(|parent| goes[parent])
                    && !kept.contains(&object.id);
            if goes[row] {
                gone.extend(object.components.iter().map(|part| part.id.clone()));
            }
        }
    }

    /// The topmost objects of a part that `host.keep` or a Keep Across
    /// Scenes component keeps.
    fn kept_in(&self, component: &str, marked: &BTreeSet<String>) -> Vec<String> {
        let Some(&root) = self.object_indices.get(&world_part_root(component)) else {
            return Vec::new();
        };
        let keeps = |row: usize| {
            let object = &self.scene.objects[row];
            marked.contains(&object.id)
                || object.components.iter().any(|component| {
                    component.enabled && matches!(component.kind, Component::KeepAcrossScenes)
                })
        };
        let above = |row: usize| {
            std::iter::successors(self.hierarchy.parents[row], |&row| {
                self.hierarchy.parents[row]
            })
        };
        (0..self.scene.objects.len())
            .filter(|&row| {
                keeps(row)
                    && above(row).any(|row| row == root)
                    && !above(row).take_while(|&row| row != root).any(keeps)
            })
            .map(|row| self.scene.objects[row].id.clone())
            .collect()
    }
}

impl Engine {
    /// Decide which parts the next tick places and takes away.
    pub(super) fn plan_world_parts(&self, runtime: &mut Runtime) {
        let Some(world) = &mut runtime.component_world else {
            return;
        };
        world.parts.due = None;
        if world.parts.parts.is_empty() {
            return;
        }
        let plan = world.plan_parts(&runtime.draw_frame, runtime.tick + 1, false);
        let due = world.due_parts(plan, self, &runtime.scene_flow.kept.marked);
        world.take_in(&due);
        world.parts.due = (!due.is_empty()).then(|| Rc::new(due));
    }

    /// Queue the parts a scene starts with.
    pub(super) fn start_world_parts(
        &self,
        world: &mut ComponentWorld,
        draw: &rot_scene::SceneDrawFrame,
        topology: &mut TopologyEdits,
    ) {
        world.parts = WorldParts::holding(std::mem::take(&mut world.parts.held));
        world.parts.sync(&world.scene);
        if world.parts.parts.is_empty() {
            return;
        }
        let plan = world.plan_parts(draw, 0, true);
        let due = Rc::new(world.due_parts(plan, self, &BTreeSet::new()));
        world.take_in(&due);
        due.queue(topology);
        world.parts.due = Some(due);
    }

    /// Take note of what a tick did to the parts, once it is committed.
    pub(super) fn settle_world_parts(&self, runtime: &mut Runtime) {
        let Some(world) = &mut runtime.component_world else {
            return;
        };
        let session = world.part_session();
        let left = |component: &str, here: &HashMap<String, usize>| {
            if let Some(session) = &session {
                session.parts.left(component, |id| here.contains_key(id));
            }
        };
        // Those whose World Part went: with the part or the scene that held
        // it, or destroyed by a script.
        let lost = std::mem::take(&mut world.parts.lost);
        for component in &lost {
            left(component, &world.object_indices);
        }
        let Some(due) = world.parts.due.take() else {
            if !lost.is_empty() {
                world.let_go(&runtime.scene_flow.assets.loads);
            }
            return;
        };
        for component in &due.leaving {
            world.parts.set(component, Stage::Away);
            left(component, &world.object_indices);
        }
        for component in &due.forget {
            world.parts.set(component, Stage::Away);
        }
        let mut failed = due.failed.take();
        let refused = due.refused.take();
        let mut loads = due.loads.take();
        for arrival in &due.arrivals {
            let component = &arrival.placed.component;
            let root = world_part_root(component);
            let refusal = refused.iter().find(|(id, _)| *id == root);
            if let Some((_, message)) = refusal {
                failed.push((component.clone(), message.clone()));
            }
            // Its World Part may have gone in this very tick.
            if refusal.is_some() || world.parts.row(component).is_none() {
                loads.retain(|(id, _)| id != component);
                continue;
            }
            let content = arrival.content.clone();
            world.parts.set(component, Stage::Placed(content));
            if let Some(session) = &session {
                session.parts.placed(&arrival.placed);
            }
        }
        let loads: Vec<_> = loads.into_iter().map(|(_, load)| load).collect();
        runtime.scene_flow.add_loads(&loads);
        crate::net_spawn::log_warnings(&mut runtime.script_logs, due.notes.take());
        if !due.moves_nothing() || !lost.is_empty() {
            world.let_go(&runtime.scene_flow.assets.loads);
        }
        let mut jobs = Vec::new();
        for component in &due.begin {
            let Some(row) = world.parts.row(component) else {
                continue;
            };
            match world.part_order(row, self) {
                Ok(order) => {
                    let job = Job::new(order);
                    jobs.push(Arc::clone(&job));
                    world.parts.parts[row].stage = Stage::Coming {
                        tick: runtime.tick + ARRIVAL_TICKS,
                        job,
                    };
                }
                Err(message) => failed.push((component.clone(), message)),
            }
        }
        begin(jobs);
        for (component, message) in failed {
            let Some(row) = world.parts.row(&component) else {
                continue;
            };
            world.parts.parts[row].stage = Stage::Failed;
            let (object, _, settings) = world.world_part(row);
            runtime.script_logs.push(crate::ScriptLog {
                binding_id: String::new(),
                object_id: object.id.clone(),
                level: crate::ScriptLogLevel::Warning,
                message: format!(
                    "World Part \"{}\" left out {}: {message}",
                    object.name,
                    settings.scene.as_deref().unwrap_or("its scene"),
                ),
                location: None,
            });
        }
    }
}

impl Runtime {
    /// What the host's [`crate::part_assets::PartAssets`] read for each part
    /// that is in the game.
    pub fn world_part_content(&self) -> impl Iterator<Item = &Arc<PartContent>> {
        let worlds = self.component_world.iter();
        worlds.flat_map(|world| world.parts.content())
    }

    /// The same with what is loaded by address: all that comes and goes.
    pub fn held_content(&self) -> impl Iterator<Item = &Arc<PartContent>> {
        self.world_part_content()
            .chain(self.scene_flow.assets.loads.content())
    }

    /// The imported meshes the run holds: the engine's, those of the parts in
    /// the game, and those that an object which stayed names.
    pub fn meshes(&self) -> Option<&crate::CollisionMeshes> {
        let world = self.component_world.as_ref()?;
        Some(&world.collision_meshes)
    }

    /// The clips the run holds, by the same rule.
    pub fn clips(&self) -> Option<&crate::Clips> {
        Some(&self.component_world.as_ref()?.clips)
    }

    /// The World Parts of the running scene by component ID, in scene order.
    pub fn world_parts(&self) -> Vec<(String, WorldPartState)> {
        let parts = self.component_world.iter().flat_map(|w| &w.parts.parts);
        parts
            .map(|part| (part.component.clone(), part.stage.state()))
            .collect()
    }
}
