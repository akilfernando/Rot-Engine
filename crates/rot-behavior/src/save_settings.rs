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
