//! Tell scripts what broke in the last step, in the fixed-step transaction
//! after contact callbacks and before particle hits and `on_update`.
use super::*;
use crate::physics::joint_break::JointBreakEvent;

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
