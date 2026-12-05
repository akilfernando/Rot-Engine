//! The engine-owned mixer and binding preference domains within the default slot.
use rot_scene::{
    audio_mixer::AudioMixerSettings,
    input::{BindingOverride, SessionBindings},
};
use rot_support::save_data::SaveMap;
use serde_json::Value;

const BINDINGS: &str = "bindings";
const VOLUMES: &str = "volumes";
const LANGUAGE: &str = "language";

/// The language the player last chose, if one is saved.
pub(super) fn language(settings: &SaveMap) -> Option<&str> {
    settings.get(LANGUAGE).and_then(Value::as_str)
}

pub(super) fn set_language(settings: &mut SaveMap, language: &str) {
    settings.insert(LANGUAGE.into(), Value::from(language));
}

pub(super) fn apply(
    settings: &SaveMap,
    mixer: &mut AudioMixerSettings,
    bindings: &mut SessionBindings,
) {
    if let Some(volumes) = settings.get(VOLUMES).and_then(Value::as_object) {
        for bus in &mut mixer.buses {
            if let Some(value) = volumes
                .get(&bus.id)
                .and_then(Value::as_f64)
                .filter(|value| (0.0..=1.0).contains(value))
            {
                bus.volume = value as f32;
            }
        }
    }
    if let Some(saved) = settings.get(BINDINGS).and_then(Value::as_object) {
        for (action, value) in saved {
            if let Ok(binding) = serde_json::from_value::<BindingOverride>(value.clone()) {
                bindings.restore_override(action, binding);
            }
        }
    }
}

pub(super) fn set_volumes(settings: &mut SaveMap, volumes: impl Iterator<Item = (String, f32)>) {
    domain(settings, VOLUMES).extend(volumes.map(|(id, volume)| (id, Value::from(volume))));
}

pub(super) fn set_binding(settings: &mut SaveMap, action: &str, bindings: &SessionBindings) {
    if let Some(binding) = bindings.saved_override(action) {
        if let Ok(value) = serde_json::to_value(binding) {
            domain(settings, BINDINGS).insert(action.into(), value);
        }
    } else if let Some(saved) = settings.get_mut(BINDINGS).and_then(Value::as_object_mut) {
        saved.remove(action);
        if saved.is_empty() {
            settings.remove(BINDINGS);
        }
    }
}

pub(super) fn reset_bindings(settings: &mut SaveMap) {
    settings.remove(BINDINGS);
}

fn domain<'a>(settings: &'a mut SaveMap, name: &str) -> &'a mut SaveMap {
    let value = settings
        .entry(name)
        .or_insert_with(|| Value::Object(SaveMap::new()));
    if !value.is_object() {
        *value = Value::Object(SaveMap::new());
    }
    value.as_object_mut().expect("settings domain is an object")
}

const QUALITY: &str = "quality";
const CAMERA_SHAKE: &str = "camera_shake";

/// The camera shake scale the player last chose, if saved.
pub(super) fn shake_scale(settings: &SaveMap) -> Option<f64> {
    settings
        .get(CAMERA_SHAKE)
        .and_then(Value::as_f64)
        .filter(|scale| (0.0..=1.0).contains(scale))
}

pub(super) fn set_shake_scale(settings: &mut SaveMap, scale: f64) {
    settings.insert(CAMERA_SHAKE.into(), Value::from(scale));
}

/// The quality level and render scale the player last chose, if saved.
pub(super) fn quality(settings: &SaveMap) -> Option<rot_scene::quality::QualityChoice> {
    let saved = settings.get(QUALITY)?.as_object()?;
    let level = saved
        .get("level")
        .and_then(Value::as_str)
        .and_then(rot_scene::quality::PlayerQuality::parse)?;
    let render_scale = saved
        .get("render_scale")
        .and_then(Value::as_f64)
        .and_then(|scale| rot_scene::quality::RenderScale::new(scale).ok());
    Some(rot_scene::quality::QualityChoice {
        level,
        render_scale,
    })
}

pub(super) fn set_quality(settings: &mut SaveMap, choice: rot_scene::quality::QualityChoice) {
    let mut saved = SaveMap::new();
    saved.insert("level".into(), Value::from(choice.level.name()));
    if let Some(scale) = choice.render_scale {
        saved.insert("render_scale".into(), Value::from(scale.get()));
    }
    settings.insert(QUALITY.into(), Value::Object(saved));
}

const WINDOW: &str = "window";

/// The window the player last chose (`host.window.set`, F11), if saved.
/// Only the fields chosen are saved; a field that does not read as valid
/// is left out, so a damaged entry starts with the project's value.
pub(super) fn window(settings: &SaveMap) -> Option<rot_scene::window_settings::WindowChange> {
    use rot_scene::window_settings::{WindowChange, WindowMode, MAX_SIZE_ARGUMENT};
    let saved = settings.get(WINDOW)?.as_object()?;
    let size = |name: &str| {
        saved
            .get(name)
            .and_then(Value::as_u64)
            .filter(|value| (1..=u64::from(MAX_SIZE_ARGUMENT)).contains(value))
            .map(|value| value as u32)
    };
    let change = WindowChange {
        mode: saved
            .get("mode")
            .and_then(Value::as_str)
            .and_then(WindowMode::parse),
        size: size("width").zip(size("height")).map(|(w, h)| [w, h]),
        vsync: saved.get("vsync").and_then(Value::as_bool),
    };
    (!change.is_empty()).then_some(change)
}

/// Save a request: a reset removes the saved window, then the fields it
/// names are written over what was saved. Nothing is written for a game
/// that never asks.
pub(super) fn update_window(
    settings: &mut SaveMap,
    request: &rot_scene::window_settings::WindowRequest,
) {
    if request.reset {
        settings.remove(WINDOW);
    }
    let change = request.change;
    if change.is_empty() {
        return;
    }
    let saved = domain(settings, WINDOW);
    if let Some(mode) = change.mode {
        saved.insert("mode".into(), Value::from(mode.name().to_ascii_lowercase()));
    }
    if let Some([width, height]) = change.size {
        saved.insert("width".into(), Value::from(width));
        saved.insert("height".into(), Value::from(height));
    }
    if let Some(vsync) = change.vsync {
        saved.insert("vsync".into(), Value::from(vsync));
    }
}
