//! Plays a Timeline's property tracks: each tick a playing Timeline writes
//! its keyed values where a script's setter would, before scripts run.
use std::collections::{BTreeMap, HashMap};

use rot_scene::component_audio::{AudioCommand, SourceAction};
use rot_scene::component_scene::{CameraView, Component, ComponentScene, TransformLens};
use rot_scene::game_ui::UiOverride;
use rot_scene::timeline::Timeline;
use rot_scene::timeline_property::{KeyableField, TimelineValue};
use rot_scene::{LightRuntimeOverride, MeshRuntimeOverride, RuntimeVisualOverrides};

use crate::source_audio::SourceStates;
use crate::sprite_animation::{self, SpriteStates};

/// Where a keyed field goes in Play: the same place the script setter for
/// it writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    /// `Light:set_intensity`.
    LightIntensity,
    /// `Light:set_color`.
    LightColor,
    /// `MeshRenderer:set_tint`.
    MeshTint,
    /// `Camera:set_fov`.
    CameraFov,
    /// `AudioSource:set_volume`.
    AudioVolume,
    /// `AudioSource:set_pitch`.
    AudioPitch,
    /// `AudioSource:set_looping`.
    AudioLooping,
    /// `SpriteRenderer:set_frame`.
    SpriteFrame,
    /// `UiText:set_color` and `UiImage:set_color`.
    UiColor,
    /// `UiImage:set_fill`.
    UiFill,
}

impl Route {
    pub(crate) fn of(component_type: &str, field: &str) -> Option<Self> {
        Some(match (component_type, field) {
            ("light", "intensity") => Self::LightIntensity,
            ("light", "color") => Self::LightColor,
            ("mesh_renderer", "tint") => Self::MeshTint,
            ("camera", "view.vertical_fov_degrees") => Self::CameraFov,
            ("audio_source", "volume") => Self::AudioVolume,
            ("audio_source", "pitch") => Self::AudioPitch,
            ("audio_source", "looping") => Self::AudioLooping,
            ("sprite_renderer", "frame") => Self::SpriteFrame,
            ("ui_text" | "ui_image", "color") => Self::UiColor,
            ("ui_image", "fill") => Self::UiFill,
            _ => return None,
        })
    }
}

/// A property track found in the scene when Play read it.
#[derive(Clone, Debug)]
pub(crate) struct PropertySlot {
    /// Index of the track in the Timeline's list.
    track: usize,
    /// Index of the object holding the component.
    pub(crate) owner: usize,
    component: usize,
    component_id: String,
    field: KeyableField,
    route: Route,
}

/// The property tracks of one Timeline that Play can follow. A track whose
/// object, component or field is missing is left out and does nothing.
pub(crate) fn resolve(
    scene: &ComponentScene,
    timeline: &Timeline,
    indices: &HashMap<&str, usize>,
) -> Vec<PropertySlot> {
    timeline
        .property_tracks
        .iter()
        .enumerate()
        .filter_map(|(track, property)| {
            let found = property
                .resolve(scene, |id| indices.get(id).copied())
                .ok()?;
            Some(PropertySlot {
                track,
                owner: found.owner,
                component: found.component,
                component_id: property.component.clone(),
                field: found.field,
                route: Route::of(found.component_type, &property.field)?,
            })
        })
        .collect()
}

/// What a keyed field shows now in Play, to skip writing the same value.
pub(crate) struct Present<'a> {
    pub(crate) overrides: &'a RuntimeVisualOverrides,
    pub(crate) audio: &'a SourceStates,
    pub(crate) sprites: Option<&'a SpriteStates>,
}

impl Present<'_> {
    fn value(&self, scene: &ComponentScene, slot: &PropertySlot) -> Option<TimelineValue> {
        let id = slot.component_id.as_str();
        let component = &scene.objects[slot.owner].components[slot.component].kind;
        let light = self.overrides.lights.get(id);
        let ui = self.overrides.ui.get(id);
        let audio = self.audio.get(id);
        Some(match (slot.route, component) {
            (Route::LightIntensity, Component::Light { intensity, .. }) => TimelineValue::Number(
                light
                    .and_then(|light| light.intensity)
                    .unwrap_or(*intensity),
            ),
            (Route::LightColor, Component::Light { color, .. }) => {
                TimelineValue::Rgb(light.and_then(|light| light.color).unwrap_or(*color))
            }
            (Route::MeshTint, Component::MeshRenderer { tint, .. }) => TimelineValue::Rgba(
                self.overrides
                    .meshes
                    .get(id)
                    .and_then(|mesh| mesh.tint)
                    .unwrap_or(*tint),
            ),
            (Route::CameraFov, Component::Camera { view, .. }) => {
                let CameraView::Transform(TransformLens::Perspective(lens)) = view else {
                    return None;
                };
                TimelineValue::Number(
                    self.overrides
                        .camera_fovs
                        .get(id)
                        .copied()
                        .unwrap_or(lens.vertical_fov_degrees),
                )
            }
            (Route::AudioVolume, Component::AudioSource(source)) => {
                TimelineValue::Number(audio.map_or(source.volume, |state| state.volume))
            }
            (Route::AudioPitch, Component::AudioSource(source)) => {
                TimelineValue::Number(audio.map_or(source.pitch, |state| state.pitch))
            }
            (Route::AudioLooping, Component::AudioSource(source)) => {
                TimelineValue::Toggle(audio.map_or(source.looping, |state| state.looping))
            }
            (Route::SpriteFrame, Component::SpriteRenderer(sprite)) => TimelineValue::Number(
                self.sprites
                    .and_then(|states| states.get(id))
                    .map_or(sprite.frame, |state| state.frame) as f32,
            ),
            (Route::UiColor, Component::UiText(text)) => {
                TimelineValue::Rgba(ui.and_then(|ui| ui.color).unwrap_or(text.color))
            }
            (Route::UiColor, Component::UiImage(image)) => {
                TimelineValue::Rgba(ui.and_then(|ui| ui.color).unwrap_or(image.color))
            }
            (Route::UiFill, Component::UiImage(image)) => {
                TimelineValue::Number(ui.and_then(|ui| ui.fill).unwrap_or(image.fill))
            }
            _ => return None,
        })
    }
}

/// The keyed values playing Timelines wrote in a tick, staged like a
/// script's setters.
#[derive(Debug, Default)]
pub(crate) struct PropertyWrites {
    pub(crate) lights: BTreeMap<String, LightRuntimeOverride>,
    pub(crate) meshes: BTreeMap<String, MeshRuntimeOverride>,
    pub(crate) fovs: BTreeMap<String, f32>,
    pub(crate) ui: BTreeMap<String, UiOverride>,
    pub(crate) sprites: Vec<sprite_animation::Command>,
    pub(crate) audio: Vec<AudioCommand>,
}

impl PropertyWrites {
    pub(crate) fn is_empty(&self) -> bool {
        self.lights.is_empty()
            && self.meshes.is_empty()
            && self.fovs.is_empty()
            && self.ui.is_empty()
            && self.sprites.is_empty()
            && self.audio.is_empty()
    }

    /// Write each track's value at `time` that differs from what shows now.
    /// A later Timeline's write to the same field replaces an earlier one.
    pub(crate) fn sample(
        &mut self,
        scene: &ComponentScene,
        timeline: &Timeline,
        slots: &[PropertySlot],
        time: f32,
        present: &Present<'_>,
        enabled: impl Fn(usize) -> bool,
    ) {
        for slot in slots {
            if !enabled(slot.owner) {
                continue;
            }
            let Some(value) = timeline.property_tracks[slot.track].sample(time, slot.field) else {
                continue;
            };
            if present.value(scene, slot).as_ref() == Some(&value) {
                continue;
            }
            self.write(slot, value);
        }
    }

    fn write(&mut self, slot: &PropertySlot, value: TimelineValue) {
        let id = slot.component_id.clone();
        let audio = |action| AudioCommand {
            source_id: id.clone(),
            action,
        };
        match (slot.route, value) {
            (Route::LightIntensity, TimelineValue::Number(value)) => {
                self.lights.entry(id).or_default().intensity = Some(value);
            }
            (Route::LightColor, TimelineValue::Rgb(color)) => {
                self.lights.entry(id).or_default().color = Some(color);
            }
            (Route::MeshTint, TimelineValue::Rgba(tint)) => {
                self.meshes.entry(id).or_default().tint = Some(tint);
            }
            (Route::CameraFov, TimelineValue::Number(fov)) => {
                self.fovs.insert(id, fov);
            }
            (Route::AudioVolume, TimelineValue::Number(volume)) => {
                let command = audio(SourceAction::SetVolume(volume));
                self.audio.push(command);
            }
            (Route::AudioPitch, TimelineValue::Number(pitch)) => {
                let command = audio(SourceAction::SetPitch(pitch));
                self.audio.push(command);
            }
            (Route::AudioLooping, TimelineValue::Toggle(looping)) => {
                let command = audio(SourceAction::SetLooping(looping));
                self.audio.push(command);
            }
            (Route::SpriteFrame, TimelineValue::Number(frame)) => {
                self.sprites.push(sprite_animation::Command {
                    id,
                    action: sprite_animation::Action::SetFrame(frame.max(0.0) as u32),
                });
            }
            (Route::UiColor, TimelineValue::Rgba(color)) => {
                self.ui.entry(id).or_default().color = Some(color);
            }
            (Route::UiFill, TimelineValue::Number(fill)) => {
                self.ui.entry(id).or_default().fill = Some(fill);
            }
            _ => {}
        }
    }

    /// Move the values into a tick's writes before scripts add theirs, so a
    /// script's setter for the same field, applied after, wins.
    pub(crate) fn stage(&mut self, writes: &mut crate::lua_component::CallbackWrites) -> bool {
        if self.is_empty() {
            return false;
        }
        for (id, light) in std::mem::take(&mut self.lights) {
            let entry = writes.lights.entry(id).or_default();
            entry.intensity = entry.intensity.or(light.intensity);
            entry.color = entry.color.or(light.color);
        }
        for (id, mesh) in std::mem::take(&mut self.meshes) {
            let entry = writes.meshes.entry(id).or_default();
            entry.tint = entry.tint.or(mesh.tint);
        }
        for (id, fov) in std::mem::take(&mut self.fovs) {
            writes.cameras.fovs.entry(id).or_insert(fov);
        }
        for (id, ui) in std::mem::take(&mut self.ui) {
            let entry = writes.ui.entry(id).or_default();
            entry.color = entry.color.or(ui.color);
            entry.fill = entry.fill.or(ui.fill);
            entry.anchored = entry.anchored.or(ui.anchored);
            entry.size = entry.size.or(ui.size);
            entry.opacity = entry.opacity.or(ui.opacity);
            entry.tweens = entry.tweens.or(ui.tweens);
        }
        writes.sprites.splice(0..0, self.sprites.drain(..));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_play_changes_has_a_route() {
        for (kind, field) in rot_scene::timeline_property::PLAYED_FIELDS {
            assert!(Route::of(kind, field).is_some(), "{kind}.{field}");
        }
    }
}
