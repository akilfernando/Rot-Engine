//! `on_late_update`: after every `on_update` and coroutine of a tick, in
//! script slot order, with Object reads showing the poses staged so far.
use super::*;
use lua_component::Poses;

/// What the late pass needs from the running tick.
pub(super) struct LatePass<'a> {
    pub(super) world: &'a ComponentWorld,
    pub(super) authoring: &'a Authoring,
    pub(super) queries: Option<&'a crate::spatial_host::QueryInvocation>,
    pub(super) dt: f64,
    pub(super) next: u64,
    pub(super) debugger_armed: bool,
}

impl LatePass<'_> {
    fn runs(&self, modules: &Modules, index: usize) -> bool {
        let slot = &self.world.scripts[index];
        slot.active
            && !(self.world.lifecycle_pending
                && !self.world.hierarchy.effectively_enabled[slot.owner_index])
            && modules.instances[index]
                .as_ref()
                .is_some_and(Module::handles_late_update)
    }
}

impl Engine {
    /// Run each active `on_late_update`. Returns whether a pose a batched
    /// script holds may have moved, so the batch takes the new poses next
    /// tick. Writes through `Object:set_transform` always count, as they do
    /// from event listeners and coroutines.
    pub(super) fn run_late_updates(
        &self,
        callback: &CurrentCallback,
        modules: &mut Modules,
        staged: &mut Option<Vec<Transform>>,
        pass: LatePass<'_>,
    ) -> Result<bool, Diagnostic> {
        if !(0..pass.world.scripts.len()).any(|index| pass.runs(modules, index)) {
            return Ok(false);
        }
        let committed = &pass.world.local_transforms;
        // Writes still pending from listeners, callees and coroutines go first.
        let mut moved = callback.flush_pending_transforms(committed, staged);
        let previous = match staged.as_deref() {
            Some(local) => Some(callback.swap_poses(staged_poses(pass.world, local)?)),
            None => None,
        };
        let result = self.late_updates(callback, modules, staged, &pass);
        if let Some(previous) = previous {
            callback.swap_poses(previous);
        }
        moved |= result?;
        Ok(moved)
    }

    fn late_updates(
        &self,
        callback: &CurrentCallback,
        modules: &mut Modules,
        staged: &mut Option<Vec<Transform>>,
        pass: &LatePass<'_>,
    ) -> Result<bool, Diagnostic> {
        let committed = &pass.world.local_transforms;
        let mut moved = false;
        // A batched script keeps its own copy of its owner's pose. Moving any
        // other object needs no copy refreshed, which at 10,000 batched
        // scripts would cost as much again as the batch itself.
        let mut batch_owned: Option<Vec<bool>> = None;
        for (index, slot) in pass.world.scripts.iter().enumerate() {
            if !pass.runs(modules, index) {
                continue;
            }
            let binding = &pass.authoring.bindings[&slot.component_id];
            let context = |error: Diagnostic| {
                error.context(
                    &slot.component_id,
                    binding,
                    pass.authoring.sources.get(&binding.source_id),
                )
            };
            modules.max_attempt = modules.max_attempt.max(pass.next);
            let module = modules.instances[index]
                .as_mut()
                .expect("checked late update");
            if pass.debugger_armed {
                if let Some(session) = self.debugger.borrow_mut().as_mut() {
                    session.context(crate::debug::Context {
                        source_id: binding.source_id.clone(),
                        source_hash: module.source_hash.clone(),
                        binding_id: slot.component_id.clone(),
                        object_id: Some(slot.owner_id.clone()),
                        phase: Phase::Update,
                    });
                }
            }
            let original = staged.as_deref().unwrap_or(committed)[slot.owner_index].clone();
            let result = {
                let snapshot = callback.snapshot();
                let _slot = lua_component::push_slot_override(&snapshot, index);
                self.binding_count.set(0);
                module.late_update(self, &original, pass.dt, pass.next)
            };
            if pass.debugger_armed {
                if let Some(session) = self.debugger.borrow_mut().as_mut() {
                    session.clear();
                }
            }
            let implicit = result.map_err(context)?;
            moved |= callback.flush_pending_transforms(committed, staged);
            if let Some(pose) = implicit {
                if slot.movement == ScriptMovement::KinematicSphere {
                    pass.queries
                        .expect("kinematic snapshot")
                        .validate_kinematic_output(&slot.component_id, &original, &pose)
                        .map_err(|message| {
                            context(diag(DiagnosticCode::InvalidOutput, Phase::Output, &message))
                        })?;
                }
                let owned = batch_owned.get_or_insert_with(|| {
                    let mut owned = vec![false; committed.len()];
                    for &owner in modules.batch.iter().flat_map(|b| &b.owner_index_vec) {
                        owned[owner] = true;
                    }
                    owned
                });
                moved |= owned[slot.owner_index];
                stage_transform_write(committed, staged, slot.owner_index, pose);
            }
        }
        Ok(moved)
    }
}

/// Local, world and rotation poses for the staged local transforms.
fn staged_poses(world: &ComponentWorld, local: &[Transform]) -> Result<Poses, Diagnostic> {
    let mut matrices = Vec::with_capacity(local.len());
    let mut rotations = Vec::with_capacity(local.len());
    world
        .scene
        .resolve_world_matrices_and_rotations_into(
            &world.hierarchy,
            local,
            &mut matrices,
            &mut rotations,
        )
        .map_err(invalid_commit)?;
    Ok(Poses {
        local: Arc::new(local.to_vec()),
        world: Arc::new(matrices),
        rotations: Arc::new(rotations),
    })
}
