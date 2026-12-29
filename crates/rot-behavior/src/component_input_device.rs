//! Tell scripts that the player picked up the other device, as
//! `on_input_device_changed`, in the tick whose frame carries the change,
//! and give the Canvas the prompts for it.
use super::*;
use rot_scene::input::{ActionPrompts, GamepadLabels, InputDevice, SessionBindings};

/// The prompts the Canvas shows, made again only when something they are
/// made from changes.
#[derive(Clone, Debug, Default)]
pub(crate) struct Prompts {
    from: Option<(Arc<SessionBindings>, InputDevice, Strings)>,
    shown: Arc<ActionPrompts>,
}

type Strings = Arc<BTreeMap<String, String>>;

impl Prompts {
    pub(crate) fn update(
        &mut self,
        bindings: &Arc<SessionBindings>,
        device: InputDevice,
        labels: GamepadLabels,
        strings: &Strings,
    ) -> &Arc<ActionPrompts> {
        let same = self.from.as_ref().is_some_and(|(seen, on, words)| {
            Arc::ptr_eq(seen, bindings) && *on == device && Arc::ptr_eq(words, strings)
        });
        if !same {
            self.shown = Arc::new(ActionPrompts::new(bindings, device, labels, &|key| {
                strings.get(key).cloned()
            }));
            self.from = Some((Arc::clone(bindings), device, Arc::clone(strings)));
        }
        &self.shown
    }
}

/// Give the frame and the sources the current language: the Canvas's strings,
/// and the pictures and sounds it uses instead.
pub(super) fn publish_language(
    flow: &crate::scene_flow::SceneFlow,
    frame: &mut rot_scene::SceneDrawFrame,
    audio: &mut crate::source_audio::SourceRuntime,
) {
    frame.set_ui_strings(flow.ui_strings());
    frame.set_language_assets(flow.language_assets());
    audio.language = flow.language_assets().cloned();
}

impl Runtime {
    /// Give the frame the current language and what its Canvas's
    /// `{action:jump}` places show for the bindings and the device in use.
    pub(super) fn publish_ui_text(&mut self) {
        publish_language(
            &self.scene_flow,
            &mut self.draw_frame,
            &mut self.source_audio,
        );
        if self.draw_frame.ui().is_some() || self.draw_frame.ui_world().is_some() {
            let prompts = self.scene_flow.ui_prompts(&self.input_bindings);
            self.draw_frame.set_ui_prompts(prompts);
        }
    }
}

/// The device a pass reads as in use: a tick's frame says, and a Canvas
/// event between ticks keeps the last one unless the host names another.
pub(super) fn in_use(
    runtime: &Runtime,
    input: &ActionFrame,
    devices: &InputDevices,
    advance: bool,
) -> InputDevice {
    if !advance {
        return devices.device.unwrap_or(runtime.input_device());
    }
    match input.0.get(rot_scene::input::DEVICE_ID) {
        Some(ActionValue::Device { device }) => *device,
        _ => InputDevice::default(),
    }
}

/// Calls `on_input_device_changed` on each active script that has it, in
/// script order. Returns whether a callback moved its object.
#[allow(clippy::too_many_arguments)]
pub(super) fn dispatch(
    engine: &Engine,
    device: InputDevice,
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<bool, Diagnostic> {
    let mut had_transform_writes = false;
    for (index, slot) in world.scripts.iter().enumerate() {
        if !slot.active || !world.hierarchy.effectively_enabled[slot.owner_index] {
            continue;
        }
        let Some(module) = modules.instances[index]
            .as_mut()
            .filter(|module| module.handles_input_device())
        else {
            continue;
        };
        let binding = &authoring.bindings[&slot.component_id];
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
        let before =
            transforms.as_deref().unwrap_or(&world.local_transforms)[slot.owner_index].clone();
        let result = {
            let snapshot = callback.snapshot();
            let _slot_guard = lua_component::push_slot_override(&snapshot, index);
            module.invoke_input_device(engine, &before, device, attempt)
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
        had_transform_writes |= callback.has_pending_transforms();
        callback.flush_transform_writes(
            &world.local_transforms,
            transforms,
            slot.owner_index,
            None,
        );
        if !same_transform(&before, &pose) {
            had_transform_writes = true;
            stage_transform_write(&world.local_transforms, transforms, slot.owner_index, pose);
        }
    }
    Ok(had_transform_writes)
}
