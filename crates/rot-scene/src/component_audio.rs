//! Authored audio settings, committed commands, and render-frame emitter poses.
use crate::audio_mixer::SFX_BUS;
use crate::component_scene::{Component, ComponentScene, ObjectHierarchy, TransformCameraPose};
use crate::{validate_id, SceneError};
use glam::{DMat4, DQuat, Vec3};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rolloff {
    #[default]
    Logarithmic,
    Linear,
}

fn default_bus() -> String {
    SFX_BUS.into()
}

fn is_default_bus(bus: &str) -> bool {
    bus == SFX_BUS
}

fn one() -> f32 {
    1.0
}
fn fifty() -> f32 {
    50.0
}
fn yes() -> bool {
    true
}
fn is_one(value: &f32) -> bool {
    *value == 1.0
}
fn is_fifty(value: &f32) -> bool {
    *value == 50.0
}
fn is_zero(value: &f32) -> bool {
    *value == 0.0
}
fn is_true(value: &bool) -> bool {
    *value
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn is_logarithmic(value: &Rolloff) -> bool {
    *value == Rolloff::Logarithmic
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AudioSource {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    #[serde(default = "default_bus", skip_serializing_if = "is_default_bus")]
    pub bus: String,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volume: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub pitch: f32,
    #[serde(default, skip_serializing_if = "is_false")]
    pub looping: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub play_on_start: bool,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub spatial_blend: f32,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub min_distance: f32,
    #[serde(default = "fifty", skip_serializing_if = "is_fifty")]
    pub max_distance: f32,
    #[serde(default, skip_serializing_if = "is_logarithmic")]
    pub rolloff: Rolloff,
}

impl Default for AudioSource {
    fn default() -> Self {
        Self {
            clip: None,
            bus: default_bus(),
            volume: 1.0,
            pitch: 1.0,
            looping: false,
            play_on_start: true,
            spatial_blend: 0.0,
            min_distance: 1.0,
            max_distance: 50.0,
            rolloff: Rolloff::Logarithmic,
        }
    }
}

impl AudioSource {
    pub fn validate(&self, id: &str) -> Result<(), SceneError> {
        if let Some(clip) = &self.clip {
            validate_id(clip)?;
        }
        validate_id(&self.bus)?;
        for (label, value, min, max) in [
            ("Volume", self.volume, 0.0, 1.0),
            ("Pitch", self.pitch, 0.1, 3.0),
            ("Spatial Blend", self.spatial_blend, 0.0, 1.0),
            ("Min Distance", self.min_distance, 0.001, 1e6),
            ("Max Distance", self.max_distance, 0.001, 1e6),
        ] {
            if !(min..=max).contains(&value) {
                return Err(SceneError::Invalid(format!(
                    "Audio Source {id} {label} must be between {min} and {max}."
                )));
            }
        }
        if self.min_distance > self.max_distance {
            return Err(SceneError::Invalid(format!(
                "Audio Source {id} Max Distance must be at least Min Distance."
            )));
        }
        Ok(())
    }

    pub fn spatial_mix(&self, position: [f32; 3], listener: Option<AudioPose>) -> SpatialMix {
        let Some(listener) = listener else {
            return SpatialMix {
                gain: 1.0,
                pan: 0.0,
            };
        };
        let delta = Vec3::from_array(position) - Vec3::from_array(listener.position);
        let distance = delta.length();
        let right = Vec3::from_array(listener.forward)
            .cross(Vec3::from_array(listener.up))
            .normalize_or_zero();
        let pan = delta.normalize_or_zero().dot(right).clamp(-1.0, 1.0);
        let attenuation = if distance <= self.min_distance {
            1.0
        } else if distance >= self.max_distance {
            0.0
        } else {
            let fraction = (distance - self.min_distance) / (self.max_distance - self.min_distance);
            match self.rolloff {
                Rolloff::Linear => 1.0 - fraction,
                Rolloff::Logarithmic => (1.0 - fraction) * self.min_distance / distance,
            }
        };
        SpatialMix {
            gain: 1.0 - self.spatial_blend * (1.0 - attenuation),
            pan: pan * self.spatial_blend,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialMix {
    pub gain: f32,
    pub pan: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioPose {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

impl From<TransformCameraPose> for AudioPose {
    fn from(pose: TransformCameraPose) -> Self {
        Self {
            position: pose.eye,
            forward: pose.forward,
            up: pose.up,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Emitter {
    pub source: Arc<AudioSource>,
    pub position: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioFrame {
    pub listener: Option<AudioPose>,
    pub emitters: BTreeMap<String, Emitter>,
}

#[derive(Clone, Debug)]
pub(crate) struct AudioPlan {
    listeners: Vec<usize>,
    emitters: BTreeMap<String, (usize, Arc<AudioSource>)>,
}

impl AudioPlan {
    pub(crate) fn new(scene: &ComponentScene, hierarchy: &ObjectHierarchy) -> Option<Self> {
        let mut listeners = Vec::new();
        let mut emitters = BTreeMap::new();
        for &index in &hierarchy.order {
            if !hierarchy.effectively_enabled[index] {
                continue;
            }
            for component in scene.objects[index].components.iter().filter(|c| c.enabled) {
                match &component.kind {
                    Component::AudioSource(source) => {
                        emitters.insert(component.id.clone(), (index, Arc::new(source.clone())));
                    }
                    Component::AudioListener => {
                        listeners.push(index);
                    }
                    _ => {}
                }
            }
        }
        (!listeners.is_empty() || !emitters.is_empty()).then_some(Self {
            listeners,
            emitters,
        })
    }

    pub(crate) fn frame(
        &self,
        world: &[DMat4],
        rotations: &[DQuat],
        effective: Option<&[bool]>,
    ) -> Arc<AudioFrame> {
        let enabled = |index: usize| effective.is_none_or(|mask| mask[index]);
        let position = |index: usize| {
            let point = world[index].w_axis.truncate().as_vec3();
            point.is_finite().then(|| point.to_array())
        };
        Arc::new(AudioFrame {
            listener: self
                .listeners
                .iter()
                .copied()
                .filter(|&index| enabled(index))
                .find_map(|index| {
                    let position = position(index)?;
                    let rotation = rotations[index];
                    Some(AudioPose {
                        position,
                        forward: (rotation * -glam::DVec3::Z).as_vec3().to_array(),
                        up: (rotation * glam::DVec3::Y).as_vec3().to_array(),
                    })
                }),
            emitters: self
                .emitters
                .iter()
                .filter(|(_, (index, _))| enabled(*index))
                .filter_map(|(id, (index, source))| {
                    Some((
                        id.clone(),
                        Emitter {
                            source: Arc::clone(source),
                            position: position(*index)?,
                        },
                    ))
                })
                .collect(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioCommand {
    pub source_id: String,
    #[serde(flatten)]
    pub action: SourceAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "action", content = "value", rename_all = "snake_case")]
pub enum SourceAction {
    Play,
    Stop,
    Pause,
    SetVolume(f32),
    SetPitch(f32),
    SetLooping(bool),
    OneShot(f32),
}

#[cfg(test)]
mod mixer_tests {
    use super::*;

    #[test]
    fn older_sources_default_to_sfx_and_custom_ids_round_trip() {
        let source: AudioSource = serde_json::from_str(r#"{"clip":"bell"}"#).unwrap();
        assert_eq!(source.bus, SFX_BUS);
        assert!(serde_json::to_value(&source).unwrap().get("bus").is_none());

        let source = AudioSource {
            bus: "deleted-custom-bus".into(),
            ..source
        };
        source.validate("source").unwrap();
        let reopened: AudioSource =
            serde_json::from_value(serde_json::to_value(&source).unwrap()).unwrap();
        assert_eq!(reopened, source);
        assert!(AudioSource {
            bus: "invalid bus ID".into(),
            ..source
        }
        .validate("source")
        .is_err());
    }
}
