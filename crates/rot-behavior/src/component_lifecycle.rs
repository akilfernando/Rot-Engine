use super::*;

/// Dispatch transitions while the old object and its handles are still readable.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_lifecycle_changes(
    engine: &Engine,
    callback: &CurrentCallback,
    hierarchy: &ObjectHierarchy,
    indices: &HashMap<String, usize>,
    pending: bool,
    slots: &[ComponentScriptSlot],
    modules: &mut [Option<Module>],
    committed: &[Transform],
    transforms: &mut Option<Vec<Transform>>,
    authoring: &Authoring,
    tick: u64,
) -> Result<(), Diagnostic> {
    let Some((mut enabled, mut removed)) = callback.pending_lifecycle(hierarchy, indices, pending)
    else {
        return Ok(());
    };
    let mut active: Vec<_> = slots.iter().map(|slot| slot.active).collect();
    let mut destroyed = vec![false; slots.len()];
    // Callbacks may stage additional changes. A bounded number of waves catches
    // cycles such as on_enable disabling and on_disable enabling the same object.
    for _ in 0..64 {
        let mut invoked = false;
        for (index, (module, slot)) in modules.iter_mut().zip(slots).enumerate() {
            let Some(module) = module else { continue };
            if destroyed[index] {
                continue;
            }
            let owner = slot.owner_index;
            let remove = removed.get(owner).copied().unwrap_or(false);
            let next_enabled = enabled[owner] && !remove;
            if active[index] != next_enabled {
                active[index] = next_enabled;
                let event = if next_enabled {
                    Lifecycle::Enable
                } else {
                    Lifecycle::Disable
                };
                invoked |= invoke(
                    engine, callback, module, slot, index, event, committed, transforms, authoring,
                    tick,
                )?;
            }
            if remove {
                destroyed[index] = true;
                invoked |= invoke(
                    engine,
                    callback,
                    module,
                    slot,
                    index,
                    Lifecycle::Destroy,
                    committed,
                    transforms,
                    authoring,
                    tick,
                )?;
            }
        }
        if !invoked {
            return Ok(());
        }
        let Some(next) = callback.pending_lifecycle(hierarchy, indices, pending) else {
            return Ok(());
        };
        (enabled, removed) = next;
    }
    Err(diag(
        DiagnosticCode::InvalidOutput,
        Phase::Commit,
        "Lua lifecycle callbacks did not settle",
    ))
}

#[allow(clippy::too_many_arguments)]
fn invoke(
    engine: &Engine,
    callback: &CurrentCallback,
    module: &mut Module,
    slot: &ComponentScriptSlot,
    index: usize,
    event: Lifecycle,
    committed: &[Transform],
    transforms: &mut Option<Vec<Transform>>,
    authoring: &Authoring,
    tick: u64,
) -> Result<bool, Diagnostic> {
    let handles = module.handles_lifecycle(event);
    if !handles && !matches!(event, Lifecycle::Enable) {
        return Ok(false);
    }
    let binding = &authoring.bindings[&slot.component_id];
    let snapshot = callback.snapshot();
    let _slot_guard = lua_component::push_slot_override(&snapshot, index);
    let _debug = lua_component::debug_script(&engine.lua, &snapshot, index);
    engine.binding_count.set(0);
    module.last_attempt = tick;
    let original = &transforms.as_deref().unwrap_or(committed)[slot.owner_index];
    let output = module.lifecycle(engine, original, event).map_err(|error| {
        error.context(
            &slot.component_id,
            binding,
            authoring.sources.get(&binding.source_id),
        )
    })?;
    callback.flush_transform_writes(committed, transforms, slot.owner_index, output);
    Ok(handles)
}

struct ClosingPlay<'a>(&'a std::cell::Cell<bool>);

impl Drop for ClosingPlay<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl Engine {
    /// End a component Play session. Each remaining instance receives on_disable
    /// (if active), then on_destroy. World writes are discarded as the world closes.
    pub fn stop_components(
        &self,
        runtime: &Runtime,
    ) -> (Vec<super::super::ScriptLog>, Option<Diagnostic>) {
        match self.close_component_callbacks(runtime) {
            Ok(output) => output,
            Err(error) => (Vec::new(), Some(error)),
        }
    }

    fn close_component_callbacks(
        &self,
        runtime: &Runtime,
    ) -> Result<(Vec<super::super::ScriptLog>, Option<Diagnostic>), Diagnostic> {
        let Some(world) = &runtime.component_world else {
            return Ok((Vec::new(), None));
        };
        let Some(modules) = &world.modules else {
            return Ok((Vec::new(), None));
        };
        let mut modules = modules.borrow_mut();
        if modules.stopped {
            return Ok((Vec::new(), None));
        }
        modules.validate(self, runtime.tick)?;
        modules.stopped = true;
        if !modules.instances.iter().flatten().any(|module| {
            module.handles_lifecycle(Lifecycle::Destroy)
                || module.handles_lifecycle(Lifecycle::Disable)
        }) {
            return Ok((Vec::new(), None));
        }
        self.closing_play.set(true);
        let _closing = ClosingPlay(&self.closing_play);
        self.begin()?;
        let input = Rc::new(
            ValidatedActionFrame::neutral(runtime.input_bindings.actions())
                .map_err(|error| {
                    diag(
                        DiagnosticCode::InvalidInput,
                        Phase::Setup,
                        &error.to_string(),
                    )
                })?
                .with_devices(runtime.input_bindings(), false)
                .with_input_device(runtime.input_device()),
        );
        let queries = self
            .query_invocation_component(
                || world.query_snapshot(),
                true,
                &runtime.authoring,
                runtime.tick,
                runtime.draw_frame.scene().revision,
                runtime.kinematic_owner.as_ref(),
            )?
            .expect("stop callback query snapshot");
        let _globals = runtime.scene_flow.globals_transaction(&self.lua);
        let callback = CurrentCallback::new(
            &self.lua,
            CallbackContext {
                capture: self.script_capture().cloned(),
                input,
                lookup: &modules.lookup,
                transforms: &world.local_transforms,
                world_matrices: &world.world_matrices,
                world_rotations: &world.world_rotations,
                visual_overrides: &world.visual_overrides,
                layer_overrides: world.layer_overrides.clone(),
                animations: &world.animations,
                animator_states: Arc::new(world.animator_states.clone()),
                physics: world.physics.clone(),
                fixed_dt: self.limits.fixed_dt * runtime.time_scale(),
                fixed_frame: runtime.tick,
                scene: runtime
                    .scene_flow
                    .snapshot(runtime.scene_flow.time(), self.limits.fixed_dt),
                queries: &queries,
                audio: None,
                audio_sources: Arc::clone(&runtime.source_audio.states),
                beat_clock: runtime.source_audio.beat.clock,
                playing_particles: world.particles.playing(),
                ribbon_states: world.particles.ribbon_states(),
                sprite_states: world.sprites.states(),
                two_bone_ik_weights: Arc::clone(world.two_bone_ik.weights()),
                look_at: Arc::clone(world.two_bone_ik.looks()),
                loose: Arc::clone(&world.loose),
                blackboards: Arc::clone(world.ai.trees.boards()),
                noise_room: world.ai.trees.noise_room(),
                target_groups: Arc::clone(world.target_groups.members()),
                nav: Arc::clone(&world.nav.states),
                nav_queries: crate::navigation::NavQueries::for_world(world),
                timelines: Arc::clone(&world.timeline.states),
                events: Some(Rc::clone(&modules.events)),
                coroutines: Some(Rc::clone(&modules.coroutines)),
                host_per_slot: Some(Rc::clone(&modules.host_per_slot)),
                calls: Some(Rc::clone(&modules.calls)),
                batch_state: None,
                batch_slots: None,
                chase_cameras: runtime.draw_frame.chase_camera_samples().cloned(),
            },
        );
        let mut transforms = None;
        let mut first_error = None;
        modules.events.borrow_mut().begin_tick();
        for (index, (module, slot)) in modules.instances.iter_mut().zip(&world.scripts).enumerate()
        {
            let Some(module) = module else { continue };
            let events = slot
                .active
                .then_some(Lifecycle::Disable)
                .into_iter()
                .chain([Lifecycle::Destroy]);
            for event in events {
                if let Err(error) = invoke(
                    self,
                    &callback,
                    module,
                    slot,
                    index,
                    event,
                    &world.local_transforms,
                    &mut transforms,
                    &runtime.authoring,
                    runtime.tick,
                ) {
                    first_error.get_or_insert(error);
                }
            }
        }
        if first_error.is_none() {
            runtime
                .scene_flow
                .commit_saves(callback.take_scene_writes());
        }
        Ok((callback.take_logs(), first_error))
    }
}
