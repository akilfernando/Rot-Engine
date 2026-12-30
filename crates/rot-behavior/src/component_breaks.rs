//! What the last step broke, in the fixed-step transaction after contact
//! callbacks and before particle hits and `on_update`: scripts hear of
//! joints and Breakables, and each broken object is swapped for its pieces.
use super::*;
use crate::physics::breakable::{Break, BreakPlan};
use crate::physics::joint_break::JointBreakEvent;
use rot_scene::breakable::Breakable;
use rot_scene::component_scene::ObjectNode;

/// What one dispatch passes to every callback it runs.
pub(super) struct Stage<'a> {
    pub(super) engine: &'a Engine,
    pub(super) world: &'a ComponentWorld,
    pub(super) authoring: &'a Authoring,
    pub(super) callback: &'a CurrentCallback,
    pub(super) attempt: u64,
}

impl Stage<'_> {
    /// Run `invoke` on each active script on the object at `owner` that
    /// `handles` accepts, in script order. Returns whether one moved its
    /// object.
    fn each(
        &self,
        owner: usize,
        modules: &mut Modules,
        transforms: &mut Option<Vec<Transform>>,
        handles: impl Fn(&Module) -> bool,
        mut invoke: impl FnMut(&mut Module, &Transform) -> Result<Transform, Diagnostic>,
    ) -> Result<bool, Diagnostic> {
        let Self {
            engine,
            world,
            authoring,
            callback,
            attempt,
        } = *self;
        let mut moved = false;
        if !world.hierarchy.effectively_enabled[owner] {
            return Ok(false);
        }
        for (index, slot) in world.scripts.iter().enumerate() {
            if !slot.active
                || slot.owner_index != owner
                || !modules.instances[index].as_ref().is_some_and(&handles)
            {
                continue;
            }
            let binding = &authoring.bindings[&slot.component_id];
            let module = modules.instances[index]
                .as_mut()
                .expect("checked break callback");
            if let Some(session) = engine.debugger.borrow_mut().as_mut() {
                session.context(crate::debug::Context {
                    source_id: binding.source_id.clone(),
                    source_hash: module.source_hash.clone(),
                    binding_id: slot.component_id.clone(),
                    object_id: Some(slot.owner_id.clone()),
                    phase: Phase::Update,
                });
            }
            engine.binding_count.set(0);
            modules.max_attempt = modules.max_attempt.max(attempt);
            let before = transforms.as_deref().unwrap_or(&world.local_transforms)[owner].clone();
            let result = {
                let snapshot = callback.snapshot();
                let _slot_guard = lua_component::push_slot_override(&snapshot, index);
                invoke(module, &before)
            };
            if let Some(session) = engine.debugger.borrow_mut().as_mut() {
                session.clear();
            }
            let pose = result.map_err(|error| {
                error.context(
                    &slot.component_id,
                    binding,
                    authoring.sources.get(&binding.source_id),
                )
            })?;
            moved |= callback.has_pending_transforms();
            callback.flush_transform_writes(&world.local_transforms, transforms, owner, None);
            if !same_transform(&before, &pose) {
                moved = true;
                stage_transform_write(&world.local_transforms, transforms, owner, pose);
            }
        }
        Ok(moved)
    }

    /// Calls `on_joint_break` on the scripts of the object that owns each
    /// broken joint, then on those of the object at its other end.
    pub(super) fn joint_breaks(
        &self,
        events: &[JointBreakEvent],
        modules: &mut Modules,
        transforms: &mut Option<Vec<Transform>>,
    ) -> Result<bool, Diagnostic> {
        let mut moved = false;
        let id = |object: usize| self.world.scene.objects[object].id.as_str();
        for event in events {
            let ends = [
                Some((event.owner, event.connected)),
                event.connected.map(|other| (other, Some(event.owner))),
            ];
            for (owner, other) in ends.into_iter().flatten() {
                moved |= self.each(
                    owner,
                    modules,
                    transforms,
                    Module::handles_joint_break,
                    |module, pose| {
                        module.invoke_joint_break(
                            self.engine,
                            pose,
                            event,
                            other.map(id),
                            self.attempt,
                        )
                    },
                )?;
            }
        }
        Ok(moved)
    }
}

/// The most pieces one tick makes; the breaks past it wait for the next.
/// One object with more still breaks, on its own.
const MAX_PIECES_PER_TICK: usize = 1000;
/// How far pieces start from where the prefab has them, as a share of their
/// distance from its middle, so touching ones start apart.
const SPREAD: f32 = 0.02;

/// Tell the scripts of what breaks this tick, then swap each broken object
/// for its pieces in the tick's spawns and destroys. Returns what the
/// physics does when the tick commits, and whether a callback moved its
/// object.
pub(super) fn step(
    stage: &Stage<'_>,
    modules: &mut Modules,
    transforms: &mut Option<Vec<Transform>>,
    time: f64,
    warnings: &mut Vec<String>,
) -> Result<(BreakPlan, bool), Diagnostic> {
    let world = stage.world;
    let (breaks, expired) = due(world, time, warnings);
    let mut moved = false;
    for broken in &breaks {
        let hit = broken.hit.as_ref();
        let other = hit
            .and_then(|hit| hit.other)
            .and_then(|other| world.scene.objects.get(other))
            .map(|object| object.id.as_str());
        moved |= stage.each(
            broken.owner,
            modules,
            transforms,
            Module::handles_break,
            |module, pose| module.invoke_break(stage.engine, pose, hit, other, stage.attempt),
        )?;
    }
    if breaks.is_empty() && expired.is_empty() {
        return Ok((BreakPlan::default(), moved));
    }
    let snapshot = stage.callback.snapshot();
    let plan = swap(
        world,
        &snapshot.lookup.session,
        &mut snapshot.topology.borrow_mut(),
        &breaks,
        expired,
        time,
        warnings,
    );
    snapshot.topology_dirty.set(true);
    Ok((plan, moved))
}

/// The same for a scene without scripts.
pub(super) fn step_unheard(
    world: &ComponentWorld,
    topology: &mut TopologyEdits,
    time: f64,
    warnings: &mut Vec<String>,
) -> BreakPlan {
    let (breaks, expired) = due(world, time, warnings);
    if breaks.is_empty() && expired.is_empty() {
        return BreakPlan::default();
    }
    let (session, _) = ObjectSession::for_rebuild(None, &world.scene, &world.hierarchy);
    swap(world, &session, topology, &breaks, expired, time, warnings)
}

/// The breaks there is room for this tick, in the order they came, and the
/// pieces whose time is up.
fn due(world: &ComponentWorld, time: f64, warnings: &mut Vec<String>) -> (Vec<Break>, Vec<String>) {
    let Some(physics) = world.physics.as_ref().map(|physics| physics.borrow()) else {
        return (Vec::new(), Vec::new());
    };
    let mut made = 0;
    let mut breaks = Vec::new();
    let waiting = physics.waiting_breaks();
    let all = waiting.len();
    for broken in waiting {
        let pieces = breakable(world, broken)
            .and_then(|breakable| breakable.pieces.as_ref())
            .and_then(|asset| world.scene.runtime_prefabs.get(asset))
            .map_or(0, |prefab| prefab.scene().objects.len());
        if made + pieces > MAX_PIECES_PER_TICK && !breaks.is_empty() {
            break;
        }
        made += pieces;
        breaks.push(broken.clone());
    }
    if breaks.len() < all {
        warnings.push(format!(
            "Breakable: more than {MAX_PIECES_PER_TICK} pieces in one tick; the rest break in the next ones"
        ));
    }
    (breaks, physics.expired_pieces(time))
}

fn breakable<'a>(world: &'a ComponentWorld, broken: &Break) -> Option<&'a Breakable> {
    world
        .scene
        .objects
        .get(broken.owner)?
        .components
        .iter()
        .find_map(|component| match &component.kind {
            Component::Breakable(breakable) if component.id == broken.component_id => {
                Some(breakable)
            }
            _ => None,
        })
}

fn swap(
    world: &ComponentWorld,
    session: &ObjectSession,
    topology: &mut TopologyEdits,
    breaks: &[Break],
    expired: Vec<String>,
    time: f64,
    warnings: &mut Vec<String>,
) -> BreakPlan {
    let physics = world
        .physics
        .as_ref()
        .expect("breaks come from physics")
        .borrow();
    let mut plan = BreakPlan {
        taken: breaks
            .iter()
            .map(|broken| broken.component_id.clone())
            .collect(),
        ..Default::default()
    };
    // Children go with what they hang under, whatever hit them.
    let broken_owners: HashSet<usize> = breaks.iter().map(|broken| broken.owner).collect();
    let goes_with_parent = |topology: &TopologyEdits, owner: usize| {
        let mut above = world.hierarchy.parents[owner];
        while let Some(parent) = above {
            if broken_owners.contains(&parent)
                || topology.is_destroyed(&world.scene.objects[parent].id)
            {
                return true;
            }
            above = world.hierarchy.parents[parent];
        }
        false
    };
    let mut swaps = Vec::new();
    for broken in breaks {
        let id = &world.scene.objects[broken.owner].id;
        // One a script has destroyed leaves no pieces.
        if !topology.is_destroyed(id) && !goes_with_parent(topology, broken.owner) {
            swaps.push(broken);
        }
    }
    let mut room = topology
        .remaining_queue_rows(false)
        .saturating_sub(session.runtime_rows(&world.scene)[0]);
    for broken in swaps {
        let object = &world.scene.objects[broken.owner];
        topology.destroy(&object.id);
        let Some(breakable) = breakable(world, broken) else {
            continue;
        };
        let Some(asset) = &breakable.pieces else {
            continue;
        };
        let pose = lua_component::world_pose_to_transform(
            world.world_matrices[broken.owner],
            world.world_rotations[broken.owner],
        );
        let made =
            check(world, asset, &pose).and_then(|()| session.spawn_prefab(asset, pose, None, room));
        let mut instance = match made {
            Ok(instance) => instance,
            Err(problem) => {
                warnings.push(format!(
                    "Breakable: \"{}\" broke without pieces: {problem}",
                    object.name
                ));
                continue;
            }
        };
        if stop_loops(world, asset, &mut instance.objects) {
            warnings.push(format!(
                "Breakable: the pieces of \"{}\" lead back to themselves; those do not break again",
                object.name
            ));
        }
        spread(&mut instance.objects);
        room = room.saturating_sub(
            instance
                .objects
                .iter()
                .map(|object| 1 + object.components.len())
                .sum(),
        );
        let bodies = instance
            .objects
            .iter()
            .flat_map(|object| &object.components)
            .filter(|component| matches!(component.kind, Component::RigidBody { .. }))
            .map(|component| component.id.clone())
            .collect();
        plan.launches
            .push(physics.launch(broken, breakable.carry_speed, bodies));
        if breakable.pieces_last > 0.0 {
            plan.lasts.push((
                time + f64::from(breakable.pieces_last),
                instance.objects[0].id.clone(),
            ));
        }
        topology.spawn_prefab(instance, false);
    }
    for root in &expired {
        if world.object_indices.contains_key(root) {
            topology.destroy(root);
        }
    }
    plan.expired = expired;
    topology.attribute("");
    plan
}

/// Try the pieces where they would go, so one that cannot be there (a round
/// Collider under an uneven scale) warns instead of ending the tick.
fn check(world: &ComponentWorld, asset: &str, pose: &Transform) -> Result<(), String> {
    let prefab = world
        .scene
        .runtime_prefabs
        .get(asset)
        .ok_or("its Pieces prefab is missing")?;
    let scene = prefab.scene();
    let hierarchy = scene.validate().map_err(|error| error.to_string())?;
    let local: Vec<Transform> = scene
        .objects
        .iter()
        .map(|object| match &object.parent {
            Some(_) => object.transform.clone(),
            None => pose.clone(),
        })
        .collect();
    let (mut matrices, mut rotations) = (Vec::new(), Vec::new());
    scene
        .resolve_world_matrices_into(&hierarchy, &local, &mut matrices)
        .map_err(|error| error.to_string())?;
    scene.resolve_world_rotations_into(&hierarchy, &local, &mut rotations);
    let colliders: Vec<_> = scene
        .objects
        .iter()
        .enumerate()
        .filter(|(owner, _)| hierarchy.effectively_enabled[*owner])
        .flat_map(|(owner, object)| {
            object
                .components
                .iter()
                .flat_map(move |component| collider_slot(owner, &object.id, component))
        })
        .collect();
    validate_component_colliders(
        scene,
        &colliders,
        &local,
        &matrices,
        &rotations,
        &hierarchy.parents,
        Phase::Commit,
    )
    .map_err(|error| error.message)
}

/// Take the Breakable off every piece whose own pieces would lead back to
/// this prefab. Returns whether there was one.
fn stop_loops(world: &ComponentWorld, asset: &str, objects: &mut [ObjectNode]) -> bool {
    let mut stopped = false;
    for object in objects {
        object.components.retain(|component| {
            let Component::Breakable(breakable) = &component.kind else {
                return true;
            };
            let back = breakable
                .pieces
                .as_deref()
                .is_some_and(|pieces| leads_to(world, pieces, asset));
            stopped |= back;
            !back
        });
    }
    stopped
}

/// Whether breaking the pieces in `from`, and theirs, makes `to`.
fn leads_to(world: &ComponentWorld, from: &str, to: &str) -> bool {
    let mut seen = HashSet::new();
    let mut next = vec![from];
    while let Some(asset) = next.pop() {
        if asset == to {
            return true;
        }
        if !seen.insert(asset) {
            continue;
        }
        if let Some(prefab) = world.scene.runtime_prefabs.get(asset) {
            next.extend(rot_scene::breakable::pieces_ids(&prefab.scene().objects));
        }
    }
    false
}

/// Move the parts right under the root a little out from their middle.
fn spread(objects: &mut [ObjectNode]) {
    let root = objects[0].id.clone();
    let parts = || {
        objects
            .iter()
            .filter(|object| object.parent.as_ref() == Some(&root))
    };
    let count = parts().count();
    if count < 2 {
        return;
    }
    let mut middle = [0.0_f32; 3];
    for part in parts() {
        for (middle, at) in middle.iter_mut().zip(part.transform.translation) {
            *middle += at / count as f32;
        }
    }
    for part in objects
        .iter_mut()
        .filter(|object| object.parent.as_ref() == Some(&root))
    {
        for (at, middle) in part.transform.translation.iter_mut().zip(middle) {
            *at += (*at - middle) * SPREAD;
        }
    }
}
