//! A UI dispatch shares the fixed-step transaction without advancing simulation.
use super::*;
use rot_scene::game_ui::UiInput;

impl Engine {
    pub fn dispatch_game_ui(
        &mut self,
        runtime: &mut Runtime,
        event: &UiInput,
        devices: &InputDevices,
    ) -> Result<bool, Diagnostic> {
        let accepted = runtime.component_world.is_some()
            && match event {
                UiInput::Click(owner) => runtime
                    .draw_frame
                    .ui()
                    .is_some_and(|ui| ui.button(owner).is_some()),
                // A slider accepts a value that differs from the one it shows.
                // A toggle accepts the state it does not show.
                UiInput::ValueChanged(owner, value) => runtime.draw_frame.ui().is_some_and(|ui| {
                    ui.slider(owner).is_some_and(|(entry, slider)| {
                        ui.slider_value(entry) != Some(slider.clamp(*value))
                    }) || ui.toggle(owner).is_some_and(|(entry, toggle)| {
                        // The one that is on in a group stays on.
                        ui.toggle_on(entry) != Some(*value >= 0.5)
                            && (*value >= 0.5 || toggle.group.is_empty())
                    }) || ui.dropdown(owner).is_some_and(|(entry, _)| {
                        // A dropdown accepts another of its options.
                        let index = value.round();
                        index >= 0.0
                            && (index as usize) < ui.dropdown_options(entry).len()
                            && ui.dropdown_value(entry) != Some(index as u32)
                    })
                }),
                // An input field accepts text it may hold that differs from what it shows.
                UiInput::TextChanged(owner, text) => runtime.draw_frame.ui().is_some_and(|ui| {
                    ui.input_field(owner).is_some_and(|(entry, field)| {
                        field.accepts(text) && ui.input_text(entry) != Some(text.as_str())
                    })
                }),
                UiInput::Submit(owner) => runtime
                    .draw_frame
                    .ui()
                    .is_some_and(|ui| ui.input_field(owner).is_some()),
                // A scrolling group accepts a position it does not show.
                UiInput::Scrolled(owner, position) => runtime.draw_frame.ui().is_some_and(|ui| {
                    ui.scroll(owner).is_some_and(|scroll| {
                        ui.scroll_value(scroll).unwrap_or(0.0) != position.clamp(0.0, 1.0)
                    })
                }),
                UiInput::Menu => runtime.ui_session.menu_enabled,
                UiInput::BindingChange => devices.binding_change.is_some(),
                UiInput::DeviceChange => devices
                    .device
                    .is_some_and(|device| device != runtime.input_device()),
                UiInput::CancelCapture => true,
            };
        if !accepted {
            return Ok(false);
        }
        runtime.observe_gamepad_connection(devices.gamepad_connected);
        self.step_component_with_input(
            runtime,
            &ActionFrame::default(),
            None,
            devices,
            Some(event),
        )?;
        Ok(true)
    }
}

pub(super) fn mark_event_attempt(modules: &mut Modules, name: &str, attempt: u64) {
    for index in modules.events.borrow().subscribers(name) {
        if let Some(module) = modules.instances.get_mut(index).and_then(Option::as_mut) {
            module.last_attempt = attempt;
            modules.max_attempt = modules.max_attempt.max(attempt);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn invoke(
    engine: &Engine,
    event: &UiInput,
    world: &ComponentWorld,
    authoring: &Authoring,
    modules: &mut Modules,
    callback: &CurrentCallback,
    attempt: u64,
    transforms: &mut Option<Vec<Transform>>,
) -> Result<(), Diagnostic> {
    // The other toggles of a group that this change turned off.
    let mut switched_off = Vec::new();
    let (name, owner) = match event {
        UiInput::Click(owner) => ("ui_click", Some(owner.as_str())),
        UiInput::ValueChanged(owner, value) => {
            let Some(others) = callback.stage_slider_value(owner, *value) else {
                return Ok(());
            };
            switched_off = others;
            ("ui_value_changed", Some(owner.as_str()))
        }
        UiInput::TextChanged(owner, text) => {
            if !callback.stage_input_text(owner, text) {
                return Ok(());
            }
            ("ui_value_changed", Some(owner.as_str()))
        }
        UiInput::Submit(owner) => ("ui_submit", Some(owner.as_str())),
        UiInput::Scrolled(owner, position) => {
            if !callback.stage_scroll(owner, *position) {
                return Ok(());
            }
            ("ui_scrolled", Some(owner.as_str()))
        }
        UiInput::Menu => ("ui_menu", None),
        UiInput::BindingChange | UiInput::DeviceChange => return Ok(()),
        UiInput::CancelCapture => ("binding_capture_cancelled", None),
    };
    // The changed control first, then each toggle its group switched off:
    // every one has its own scripts called and its own event.
    let owners: Vec<Option<&str>> = std::iter::once(owner)
        .chain(switched_off.iter().map(|other| Some(other.as_str())))
        .collect();
    // Scrolling has no per-script callback, only its event.
    let scripted = !matches!(event, UiInput::Scrolled(..));
    for owner in owners {
        if let Some(owner) = owner.filter(|_| scripted) {
            for (index, slot) in world.scripts.iter().enumerate() {
                if slot.owner_id != owner
                    || !slot.active
                    || !world.hierarchy.effectively_enabled[slot.owner_index]
                {
                    continue;
                }
                let changed = matches!(event, UiInput::ValueChanged(..) | UiInput::TextChanged(..));
                let submitted = matches!(event, UiInput::Submit(_));
                let Some(module) = modules.instances[index].as_mut().filter(|module| {
                    if changed {
                        module.handles_value_changed()
                    } else if submitted {
                        module.handles_submit()
                    } else {
                        module.handles_click()
                    }
                }) else {
                    continue;
                };
                modules.max_attempt = modules.max_attempt.max(attempt);
                callback.set_active_slot(index);
                engine.binding_count.set(0);
                let before = transforms.as_deref().unwrap_or(&world.local_transforms)
                    [slot.owner_index]
                    .clone();
                let snapshot = callback.snapshot();
                let _debug = lua_component::debug_script(&engine.lua, &snapshot, index);
                let output = if changed {
                    module.invoke_value_changed(engine, &before, attempt)
                } else if submitted {
                    module.invoke_submit(engine, &before, attempt)
                } else {
                    module.invoke_click(engine, &before, attempt)
                }
                .map_err(|error| {
                    let binding = &authoring.bindings[&slot.component_id];
                    error.context(
                        &slot.component_id,
                        binding,
                        authoring.sources.get(&binding.source_id),
                    )
                })?;
                callback.flush_transform_writes(
                    &world.local_transforms,
                    transforms,
                    slot.owner_index,
                    output,
                );
            }
        }
        mark_event_attempt(modules, name, attempt);
        callback
            .emit_ui(name, owner)
            .map_err(|error| engine.error(error, Phase::Update, DiagnosticCode::Runtime))?;
    }
    Ok(())
}
