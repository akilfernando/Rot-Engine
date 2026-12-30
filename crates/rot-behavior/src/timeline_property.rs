//! Plays a Timeline's property tracks: each tick a playing Timeline writes
//! its keyed values where a script's setter would, before scripts run.
//!
//! Which fields can be keyed and where each one's writes land come from the
//! runtime field table (`rot_assets::runtime_fields`). A field that changes
//! what is drawn is written through `DrawnWrites`, the same code the stopped
//! preview draws with; every other field becomes the command its setter
//! stages.
use std::collections::{BTreeMap, HashMap};

use rot_assets::runtime_fields::{RuntimeField, WriteLands};
use rot_scene::component_audio::{AudioCommand, SourceAction};
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::game_ui::UiOverride;
use rot_scene::timeline::Timeline;
use rot_scene::timeline_property::{self as property, DrawnWrites, KeyableField, TimelineValue};
use rot_scene::{
    CameraLensOverride, LightRuntimeOverride, MeshRuntimeOverride, RuntimeVisualOverrides,
};

use crate::navigation::{AreaCommand, AreaStates, NavCommand, NavStates};
use crate::source_audio::SourceStates;
use crate::sprite_animation::{self, SpriteStates};
use crate::timeline::{TimelineCommand, TimelineStates};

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
    entry: &'static RuntimeField,
    /// The field's value in the scene Play read, for a field no write has
    /// changed yet. Play reads the scene again after any write that lands
    /// in it.
    authored: Option<TimelineValue>,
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
            let entry = property::entry(found.component_type, &property.field)?;
            let instance = &scene.objects[found.owner].components[found.component];
            Some(PropertySlot {
                track,
                owner: found.owner,
                component: found.component,
                component_id: property.component.clone(),
                field: found.field,
                entry,
                authored: property::read_field(instance, &property.field),
            })
        })
        .collect()
}

/// What a keyed field shows now in Play, to skip writing the same value:
/// the state each field's getter reads.
#[derive(Clone, Copy)]
pub(crate) struct Present<'a> {
    pub(crate) overrides: &'a RuntimeVisualOverrides,
    pub(crate) audio: &'a SourceStates,
    pub(crate) sprites: Option<&'a SpriteStates>,
    pub(crate) ribbons: Option<&'a crate::particles::RibbonStates>,
    pub(crate) nav: &'a NavStates,
    pub(crate) areas: &'a AreaStates,
    pub(crate) weights: &'a crate::two_bone_ik::Weights,
    /// The Timelines' and Animation Players' states this tick.
    pub(crate) timelines: Option<&'a TimelineStates>,
}

impl Present<'_> {
    fn value(&self, scene: &ComponentScene, slot: &PropertySlot) -> Option<TimelineValue> {
        let id = slot.component_id.as_str();
        let component = &scene.objects[slot.owner].components[slot.component].kind;
        let number = |value: Option<f32>| value.map(TimelineValue::Number);
        let toggle = |value: Option<bool>| value.map(TimelineValue::Toggle);
        let changed = match (slot.entry.lands, slot.entry.field) {
            (WriteLands::LightOverride, field) => {
                let light = self.overrides.lights.get(id);
                match field {
                    "intensity" => number(light.and_then(|light| light.intensity)),
                    "color" => light.and_then(|light| light.color).map(TimelineValue::Rgb),
                    "light_shafts" => toggle(light.and_then(|light| light.light_shafts)),
                    "kind.range" => number(light.and_then(|light| light.range)),
                    "kind.outer_degrees" => number(light.and_then(|light| light.spot_angle)),
                    "kind.shape.width" => number(light.and_then(|light| light.width)),
                    "kind.shape.height" => number(light.and_then(|light| light.height)),
                    "kind.shape.radius" => number(light.and_then(|light| light.radius)),
                    _ => None,
                }
            }
            (WriteLands::FlareOverride, field) => {
                let flare = self.overrides.flares.get(id);
                match field {
                    "intensity" => number(flare.and_then(|flare| flare.intensity)),
                    "enabled" => toggle(flare.and_then(|flare| flare.enabled)),
                    _ => None,
                }
            }
            (WriteLands::Light2dOverride, field) => {
                let light = self.overrides.lights_2d.get(id);
                match field {
                    "color" => light.and_then(|light| light.color).map(TimelineValue::Rgb),
                    "enabled" => toggle(light.and_then(|light| light.enabled)),
                    "intensity" => number(light.and_then(|light| light.intensity)),
                    "outer_radius" => number(light.and_then(|light| light.outer_radius)),
                    _ => None,
                }
            }
            (WriteLands::MeshOverride, "tint") => self
                .overrides
                .meshes
                .get(id)
                .and_then(|mesh| mesh.tint)
                .map(TimelineValue::Rgba),
            (WriteLands::MeshOverride, "enabled") => {
                toggle(self.overrides.meshes.get(id).and_then(|mesh| mesh.enabled))
            }
            (WriteLands::CameraFov, _) => number(self.overrides.camera_fovs.get(id).copied()),
            (WriteLands::CameraLens, field) => {
                let lens = self.overrides.camera_lenses.get(id);
                number(lens.and_then(|lens| match field {
                    "view.clip.near" => lens.near,
                    "view.clip.far" => lens.far,
                    "view.path.position" => lens.path_position,
                    _ => lens.size,
                }))
            }
            (WriteLands::UiOverride, field) => {
                let ui = self.overrides.ui.get(id);
                match (component, field) {
                    (_, "color") => ui.and_then(|ui| ui.color).map(TimelineValue::Rgba),
                    (_, "fill") => number(ui.and_then(|ui| ui.fill)),
                    (_, "interactable") => toggle(ui.and_then(|ui| ui.interactable)),
                    (_, "clip_children") => toggle(ui.and_then(|ui| ui.clip_children)),
                    (_, "rich_text") => toggle(ui.and_then(|ui| ui.rich_text)),
                    (Component::UiSlider(slider), "value") => {
                        number(ui.and_then(|ui| ui.value).map(|value| slider.clamp(value)))
                    }
                    (_, "is_on") => toggle(ui.and_then(|ui| ui.value).map(|value| value >= 0.5)),
                    (_, "opacity") => number(ui.and_then(|ui| ui.opacity)),
                    (_, "position.x") => number(ui.and_then(|ui| ui.anchored).map(|at| at[0])),
                    (_, "position.y") => number(ui.and_then(|ui| ui.anchored).map(|at| at[1])),
                    (_, "size.x") => number(ui.and_then(|ui| ui.size).map(|size| size[0])),
                    (_, "size.y") => number(ui.and_then(|ui| ui.size).map(|size| size[1])),
                    _ => None,
                }
            }
            (WriteLands::SoundCommand, field) => self.audio.get(id).and_then(|state| match field {
                "volume" => Some(TimelineValue::Number(state.volume)),
                "pitch" => Some(TimelineValue::Number(state.pitch)),
                "looping" => Some(TimelineValue::Toggle(state.looping)),
                _ => None,
            }),
            (WriteLands::SpriteCommand, _) => number(
                self.sprites
                    .and_then(|states| states.get(id))
                    .map(|state| state.frame as f32),
            ),
            (WriteLands::TrailCommand, _) => toggle(
                self.ribbons
                    .and_then(|states| states.trail_emitting.get(id).copied()),
            ),
            (WriteLands::NavAgentCommand, _) => {
                number(self.nav.get(id).and_then(|state| state.speed))
            }
            (WriteLands::NavAreaCommand, field) => {
                let area = self.areas.get(id);
                match field {
                    "cost" => number(area.and_then(|area| area.cost)),
                    "blocked" => toggle(area.and_then(|area| area.blocked)),
                    _ => toggle(area.and_then(|area| area.enabled)),
                }
            }
            (WriteLands::TimelineCommand, _) => number(
                self.timelines
                    .and_then(|states| states.get(id))
                    .and_then(|state| state.speed),
            ),
            (WriteLands::IkWeight, _) => number(self.weights.get(id).copied()),
            // These land in the scene, which Play reads again after.
            (WriteLands::CameraState | WriteLands::AnimatorSwitch, _) => None,
            _ => None,
        };
        changed.or_else(|| slot.authored.clone())
    }
}

/// The keyed values playing Timelines wrote in a tick, staged like a
/// script's setters.
#[derive(Debug, Default)]
pub(crate) struct PropertyWrites {
    pub(crate) lights: BTreeMap<String, LightRuntimeOverride>,
    flares: BTreeMap<String, rot_scene::lens_flare::FlareRuntimeOverride>,
    lights_2d: BTreeMap<String, rot_scene::light_2d::Light2dRuntimeOverride>,
    pub(crate) meshes: BTreeMap<String, MeshRuntimeOverride>,
    pub(crate) fovs: BTreeMap<String, f32>,
    pub(crate) lenses: BTreeMap<String, CameraLensOverride>,
    pub(crate) ui: BTreeMap<String, UiOverride>,
    pub(crate) sprites: Vec<sprite_animation::Command>,
    pub(crate) audio: Vec<AudioCommand>,
    priorities: BTreeMap<String, i32>,
    cameras_enabled: BTreeMap<String, bool>,
    pub(crate) particles: Vec<crate::particles::Command>,
    nav: Vec<(String, NavCommand)>,
    areas: Vec<(String, AreaCommand)>,
    timelines: Vec<(String, TimelineCommand)>,
    animators: BTreeMap<String, bool>,
    weights: crate::two_bone_ik::Weights,
}

impl PropertyWrites {
    pub(crate) fn is_empty(&self) -> bool {
        self.lights.is_empty()
            && self.flares.is_empty()
            && self.lights_2d.is_empty()
            && self.meshes.is_empty()
            && self.fovs.is_empty()
            && self.lenses.is_empty()
            && self.ui.is_empty()
            && self.sprites.is_empty()
            && self.audio.is_empty()
            && self.priorities.is_empty()
            && self.cameras_enabled.is_empty()
            && self.particles.is_empty()
            && self.nav.is_empty()
            && self.areas.is_empty()
            && self.timelines.is_empty()
            && self.animators.is_empty()
            && self.weights.is_empty()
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
            self.write(scene, slot, value, present);
        }
    }

    /// Stage a value where the field's setter stages it.
    fn write(
        &mut self,
        scene: &ComponentScene,
        slot: &PropertySlot,
        value: TimelineValue,
        present: &Present<'_>,
    ) {
        let instance = &scene.objects[slot.owner].components[slot.component];
        let id = slot.component_id.clone();
        let drawn = DrawnWrites {
            lights: &mut self.lights,
            flares: &mut self.flares,
            lights_2d: &mut self.lights_2d,
            meshes: &mut self.meshes,
            fovs: &mut self.fovs,
            lenses: &mut self.lenses,
            ui: &mut self.ui,
        }
        .write(slot.entry, instance, &value, present.overrides.ui.get(&id));
        if drawn {
            return;
        }
        let audio = |action| AudioCommand {
            source_id: id.clone(),
            action,
        };
        match (slot.entry.lands, slot.entry.field, value) {
            (WriteLands::SoundCommand, "volume", TimelineValue::Number(volume)) => {
                self.audio.push(audio(SourceAction::SetVolume(volume)));
            }
            (WriteLands::SoundCommand, "pitch", TimelineValue::Number(pitch)) => {
                self.audio.push(audio(SourceAction::SetPitch(pitch)));
            }
            (WriteLands::SoundCommand, "doppler", TimelineValue::Number(doppler)) => {
                self.audio.push(audio(SourceAction::SetDoppler(doppler)));
            }
            (WriteLands::SoundCommand, "occlusion", TimelineValue::Number(occlusion)) => {
                self.audio
                    .push(audio(SourceAction::SetOcclusion(occlusion)));
            }
            (WriteLands::SoundCommand, "looping", TimelineValue::Toggle(looping)) => {
                self.audio.push(audio(SourceAction::SetLooping(looping)));
            }
            (WriteLands::SpriteCommand, _, TimelineValue::Number(frame)) => {
                self.sprites.push(sprite_animation::Command {
                    id,
                    action: sprite_animation::Action::SetFrame(frame.max(0.0) as u32),
                });
            }
            (WriteLands::CameraState, "priority", TimelineValue::Number(priority)) => {
                self.priorities.insert(id, priority as i32);
            }
            (WriteLands::CameraState, "enabled", TimelineValue::Toggle(on)) => {
                self.cameras_enabled.insert(id, on);
            }
            (WriteLands::TrailCommand, _, TimelineValue::Toggle(on)) => {
                self.particles.push(crate::particles::Command {
                    id,
                    action: crate::particles::Action::TrailEmitting(on),
                });
            }
            (WriteLands::NavAgentCommand, _, TimelineValue::Number(speed)) => {
                self.nav.push((id, NavCommand::Speed(speed)));
            }
            (WriteLands::NavAreaCommand, "cost", TimelineValue::Number(cost)) => {
                self.areas.push((id, AreaCommand::Cost(cost)));
            }
            (WriteLands::NavAreaCommand, "blocked", TimelineValue::Toggle(on)) => {
                self.areas.push((id, AreaCommand::Blocked(on)));
            }
            (WriteLands::NavAreaCommand, _, TimelineValue::Toggle(on)) => {
                self.areas.push((id, AreaCommand::Enabled(on)));
            }
            (WriteLands::TimelineCommand, _, TimelineValue::Number(speed)) => {
                self.timelines.push((id, TimelineCommand::Speed(speed)));
            }
            (WriteLands::AnimatorSwitch, _, TimelineValue::Toggle(on)) => {
                self.animators.insert(id, on);
            }
            (WriteLands::IkWeight, _, TimelineValue::Number(weight)) => {
                self.weights.insert(id, weight);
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
            entry.enabled = entry.enabled.or(light.enabled);
            entry.range = entry.range.or(light.range);
            entry.spot_angle = entry.spot_angle.or(light.spot_angle);
            entry.affects_layers = entry.affects_layers.or(light.affects_layers);
            entry.light_shafts = entry.light_shafts.or(light.light_shafts);
            entry.width = entry.width.or(light.width);
            entry.height = entry.height.or(light.height);
            entry.radius = entry.radius.or(light.radius);
        }
        for (id, light) in std::mem::take(&mut self.lights_2d) {
            let entry = writes.lights_2d.entry(id).or_default();
            entry.color = entry.color.or(light.color);
            entry.enabled = entry.enabled.or(light.enabled);
            entry.intensity = entry.intensity.or(light.intensity);
            entry.outer_radius = entry.outer_radius.or(light.outer_radius);
        }
        for (id, flare) in std::mem::take(&mut self.flares) {
            let entry = writes.flares.entry(id).or_default();
            entry.intensity = entry.intensity.or(flare.intensity);
            entry.enabled = entry.enabled.or(flare.enabled);
        }
        for (id, mesh) in std::mem::take(&mut self.meshes) {
            let entry = writes.meshes.entry(id).or_default();
            entry.tint = entry.tint.or(mesh.tint);
            entry.enabled = entry.enabled.or(mesh.enabled);
        }
        for (id, fov) in std::mem::take(&mut self.fovs) {
            writes.cameras.fovs.entry(id).or_insert(fov);
        }
        for (id, lens) in std::mem::take(&mut self.lenses) {
            let entry = writes.cameras.lenses.entry(id).or_default();
            entry.near = entry.near.or(lens.near);
            entry.far = entry.far.or(lens.far);
            entry.size = entry.size.or(lens.size);
            entry.path_position = entry.path_position.or(lens.path_position);
        }
        for (id, ui) in std::mem::take(&mut self.ui) {
            let entry = writes.ui.entry(id).or_default();
            entry.color = entry.color.or(ui.color);
            entry.fill = entry.fill.or(ui.fill);
            entry.interactable = entry.interactable.or(ui.interactable);
            entry.rich_text = entry.rich_text.or(ui.rich_text);
            entry.clip_children = entry.clip_children.or(ui.clip_children);
            entry.value = entry.value.or(ui.value);
            entry.anchored = entry.anchored.or(ui.anchored);
            entry.size = entry.size.or(ui.size);
            entry.opacity = entry.opacity.or(ui.opacity);
            entry.tweens = entry.tweens.or(ui.tweens);
        }
        for (id, priority) in std::mem::take(&mut self.priorities) {
            writes.cameras.priorities.entry(id).or_insert(priority);
        }
        for (id, on) in std::mem::take(&mut self.cameras_enabled) {
            writes.cameras.enabled.entry(id).or_insert(on);
        }
        for (id, on) in std::mem::take(&mut self.animators) {
            writes.animators_enabled.entry(id).or_insert(on);
        }
        for (id, weight) in std::mem::take(&mut self.weights) {
            writes.two_bone_ik_weights.entry(id).or_insert(weight);
        }
        // Commands go first, so a script's command for the same field,
        // applied after, wins.
        writes.sprites.splice(0..0, self.sprites.drain(..));
        writes.particles.splice(0..0, self.particles.drain(..));
        writes.nav_commands.splice(0..0, self.nav.drain(..));
        writes.nav_area_commands.splice(0..0, self.areas.drain(..));
        writes
            .timeline_commands
            .splice(0..0, self.timelines.drain(..));
        true
    }
}
