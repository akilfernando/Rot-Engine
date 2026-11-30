//! Scene-only sampling of an Animator clip, with authored event markers.
use super::super::component_animator_motion::{option, picker};
use super::ComponentWorkspace;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use glam::{DMat4, DQuat, EulerRot};
use rot_render::component_preview::ComponentPreview;
use rot_scene::{
    component_scene::Component, AnimatorEvent, AnimatorStateMachine, Clip, LightKind, Transform,
};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
};

type Error = (&'static str, String);

#[derive(Clone, Copy)]
pub(in crate::scene_editor) enum PreviewKey {
    Previous,
    Next,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct AdjacentKeys {
    previous: Option<f32>,
    next: Option<f32>,
}

impl AdjacentKeys {
    fn at(clip: &Clip, seconds: f32) -> Self {
        let mut adjacent = Self::default();
        for track in clip.tracks() {
            let times = &track.times;
            let index = times.partition_point(|&time| time < seconds);
            if let Some(previous) = index.checked_sub(1).map(|index| times[index]) {
                adjacent.previous = Some(
                    adjacent
                        .previous
                        .map_or(previous, |best| best.max(previous)),
                );
            }
            // The clip validates strictly increasing times within each track.
            let after = index + usize::from(times.get(index) == Some(&seconds));
            if let Some(&next) = times.get(after) {
                adjacent.next = Some(adjacent.next.map_or(next, |best| best.min(next)));
            }
        }
        adjacent
    }

    fn get(self, key: PreviewKey) -> Option<f32> {
        match key {
            PreviewKey::Previous => self.previous,
            PreviewKey::Next => self.next,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::scene_editor) enum PreviewSource {
    #[default]
    Binding,
    State {
        name: String,
        child: Option<String>,
    },
}

impl PreviewSource {
    fn resolve<'a>(
        &self,
        binding_clip: &'a str,
        machine: Option<&'a AnimatorStateMachine>,
    ) -> Option<(&'a str, Vec<AnimatorEvent>)> {
        let Self::State { name, child } = self else {
            return Some((binding_clip, Vec::new()));
        };
        let state = machine?.states.iter().find(|state| state.name == *name)?;
        let clip = match (&state.blend, child) {
            (None, None) => state.clip.as_str(),
            (Some(blend), Some(id)) => blend
                .children
                .iter()
                .find(|child| child.clip == *id)?
                .clip
                .as_str(),
            _ => return None,
        };
        let events = state
            .events
            .iter()
            .filter(|event| event.clip.as_deref().is_none_or(|id| id == clip))
            .cloned()
            .collect();
        Some((clip, events))
    }
}

#[derive(Clone, Copy)]
pub(in crate::scene_editor) struct PreviewControls<'a> {
    pub(in crate::scene_editor) component_id: &'a str,
    seconds: f32,
    duration: f32,
    adjacent: AdjacentKeys,
    source: &'a PreviewSource,
    events: &'a [AnimatorEvent],
    reveal_controls: &'a Cell<bool>,
}

pub(super) struct AnimationPreview {
    revision: u64,
    asset_revision: u64,
    pub(super) owner_id: String,
    pub(super) component_id: String,
    clip_id: String,
    source: PreviewSource,
    events: Vec<AnimatorEvent>,
    #[cfg_attr(not(any(unix, windows)), allow(dead_code))]
    model_hash: String,
    clip: Clip,
    channels: Vec<(usize, usize)>,
    has_spots: bool,
    nodes: Vec<Node>,
    pub(super) projection: ComponentPreview,
    pub(super) seconds: f32,
    adjacent: AdjacentKeys,
    reveal_controls: Cell<bool>,
}

struct Node {
    object_index: usize,
    parent: Option<usize>,
    parent_world: DMat4,
    parent_rotation: DQuat,
    authored: Transform,
    local: Transform,
    world: DMat4,
    rotation: DQuat,
    draws: Vec<usize>,
    lights: Vec<(String, bool)>,
}

fn euler(transform: &Transform) -> DQuat {
    let [x, y, z] = transform.rotation.map(f64::from);
    DQuat::from_euler(EulerRot::ZYX, z, y, x)
}

impl AnimationPreview {
    pub(super) fn preview_worlds(&self) -> impl Iterator<Item = (usize, DMat4)> + '_ {
        self.nodes
            .iter()
            .map(|node| (node.object_index, node.world))
    }

    fn prepare(
        editor: &ComponentWorkspace,
        owner_id: &str,
        component_id: &str,
        source: PreviewSource,
    ) -> Result<Self, Error> {
        let scene = editor.session.scene();
        let (owner_index, owner) = scene
            .objects
            .iter()
            .enumerate()
            .find(|(_, object)| object.id == owner_id)
            .ok_or((
                "object_not_found",
                "Choose an existing Animator owner.".into(),
            ))?;
        let component = owner
            .components
            .iter()
            .find(|component| component.id == component_id)
            .ok_or((
                "component_not_found",
                "Choose an exact Animator component.".into(),
            ))?;
        let Component::Animator {
            binding,
            state_machine,
            ..
        } = &component.kind
        else {
            return Err(("invalid_arguments", "Choose an Animator component.".into()));
        };
        if !component.enabled || !owner.enabled {
            return Err((
                "animation_disabled",
                "Enable the Animator and its owner to preview.".into(),
            ));
        }

        let mut ancestor = editor.parents[owner_index];
        while let Some(index) = ancestor {
            if !scene.objects[index].enabled {
                return Err((
                    "animation_disabled",
                    "Enable the Animator's ancestors to preview.".into(),
                ));
            }
            ancestor = editor.parents[index];
        }

        let store = editor
            .assets
            .as_ref()
            .ok_or(("assets_loading", "Wait for project assets.".into()))?;
        let (clip_id, events) = source
            .resolve(&binding.clip, state_machine.as_ref())
            .ok_or((
                "stale_preview",
                Text::AnimatorPreviewSourceUnavailable.plain().into(),
            ))?;
        let (model, _) = store.clip_owner(clip_id).ok_or((
            "clip_unavailable",
            Text::AnimatorClipUnavailable.plain().into(),
        ))?;
        let bytes = store.clip(clip_id).ok_or((
            "clip_unavailable",
            Text::AnimatorClipUnavailable.plain().into(),
        ))?;
        let clip = Clip::decode(bytes).map_err(|error| ("clip_unavailable", error.to_string()))?;
        let base = editor
            .preview
            .as_ref()
            .map_err(|error| ("preview_unavailable", error.to_string()))?;

        let tracked = clip
            .tracks()
            .iter()
            .map(|track| {
                binding
                    .targets
                    .get(&track.node)
                    .map(String::as_str)
                    .ok_or(("invalid_clip", Text::AnimatorMissingTargets.plain().into()))
            })
            .collect::<Result<HashSet<_>, _>>()?;
        let mut nodes = Vec::<Node>::new();
        let mut indexed = HashMap::new();
        for &(index, _) in &editor.rows {
            let object = &scene.objects[index];
            let parent_index = editor.parents[index];
            let parent = parent_index
                .and_then(|parent| indexed.get(scene.objects[parent].id.as_str()).copied());
            if parent.is_none() && !tracked.contains(object.id.as_str()) {
                continue;
            }
            indexed.insert(object.id.as_str(), nodes.len());
            let parent_world = if parent.is_none() {
                parent_index.map_or(DMat4::IDENTITY, |index| editor.preview_world[index])
            } else {
                DMat4::IDENTITY
            };
            let lights = object
                .components
                .iter()
                .filter_map(|component| {
                    let Component::Light { kind, .. } = &component.kind else {
                        return None;
                    };
                    base.scene()
                        .lighting
                        .light(&component.id)
                        .map(|_| (component.id.clone(), matches!(kind, LightKind::Spot { .. })))
                })
                .collect();
            nodes.push(Node {
                object_index: index,
                parent,
                parent_world,
                parent_rotation: DQuat::IDENTITY,
                authored: object.transform.clone(),
                local: object.transform.clone(),
                world: DMat4::IDENTITY,
                rotation: DQuat::IDENTITY,
                draws: Vec::new(),
                lights,
            });
        }
        for (row, draw) in base.scene().objects.iter().enumerate() {
            if let Some(&index) = indexed.get(draw.id.as_str()) {
                nodes[index].draws.push(row);
            }
        }
        let has_spots = nodes
            .iter()
            .any(|node| node.lights.iter().any(|(_, spot)| *spot));
        if has_spots {
            for &(index, _) in &editor.rows {
                if let Some(&node) = indexed.get(scene.objects[index].id.as_str()) {
                    if nodes[node].parent.is_none() {
                        nodes[node].parent_rotation = editor.parents[index]
                            .map_or(DQuat::IDENTITY, |parent| {
                                scene.world_rotation(parent, &editor.parents)
                            });
                    }
                }
            }
        }
        let channels = clip
            .tracks()
            .iter()
            .enumerate()
            .map(|(channel, track)| {
                indexed
                    .get(binding.targets[&track.node].as_str())
                    .copied()
                    .map(|node| (channel, node))
                    .ok_or(("invalid_clip", Text::AnimatorMissingTargets.plain().into()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            revision: editor.session.revision(),
            asset_revision: store.revision(),
            owner_id: owner_id.into(),
            component_id: component_id.into(),
            clip_id: clip_id.into(),
            source,
            events,
            model_hash: model.hash.clone(),
            clip,
            channels,
            has_spots,
            nodes,
            projection: base.clone(),
            seconds: f32::NAN,
            adjacent: AdjacentKeys::default(),
            reveal_controls: Cell::new(false),
        })
    }

    fn matches(&self, editor: &ComponentWorkspace) -> bool {
        self.revision == editor.session.revision()
            && editor
                .assets
                .as_ref()
                .is_some_and(|store| store.revision() == self.asset_revision)
    }

    fn seek(&mut self, seconds: f64) -> Result<bool, Error> {
        if !(0.0..=f64::from(self.clip.duration())).contains(&seconds) {
            return Err((
                "invalid_arguments",
                "Enter a time from zero through the clip duration.".into(),
            ));
        }
        let seconds = seconds as f32;
        if self.seconds == seconds {
            return Ok(false);
        }
        for node in &mut self.nodes {
            node.local.clone_from(&node.authored);
        }
        for &(channel, node) in &self.channels {
            self.clip
                .sample_channel(channel, seconds, &mut self.nodes[node].local)
                .map_err(|error| ("invalid_clip", error.to_string()))?;
        }
        for index in 0..self.nodes.len() {
            let node = &self.nodes[index];
            let (parent_world, parent_rotation) =
                node.parent
                    .map_or((node.parent_world, node.parent_rotation), |parent| {
                        let parent = &self.nodes[parent];
                        (parent.world, parent.rotation)
                    });
            let world = parent_world * node.local.affine_matrix();
            if !world.is_finite() {
                return Err((
                    "preview_unavailable",
                    "The sampled world transform exceeds renderer precision.".into(),
                ));
            }
            let rotation = if self.has_spots {
                (parent_rotation * euler(&node.local)).normalize()
            } else {
                DQuat::IDENTITY
            };
            let node = &mut self.nodes[index];
            node.world = world;
            node.rotation = rotation;
        }
        let draws = self
            .nodes
            .iter()
            .flat_map(|node| node.draws.iter().map(|&row| (row, node.world)));
        let lights = self.nodes.iter().flat_map(|node| {
            node.lights
                .iter()
                .map(|(id, spot)| (id.as_str(), node.world, spot.then_some(node.rotation)))
        });
        self.projection
            .set_sampled_rows(draws, lights)
            .map_err(|error| ("preview_unavailable", error.to_string()))?;
        if self.projection.has_skinning() {
            self.projection
                .update_skin_worlds(
                    self.nodes
                        .iter()
                        .map(|node| (node.object_index, node.world)),
                )
                .map_err(|error| ("preview_unavailable", error.to_string()))?;
        }
        self.seconds = seconds;
        self.adjacent = AdjacentKeys::at(&self.clip, seconds);
        Ok(true)
    }

    pub(super) fn controls(&self) -> PreviewControls<'_> {
        PreviewControls {
            component_id: &self.component_id,
            seconds: self.seconds,
            duration: self.clip.duration(),
            adjacent: self.adjacent,
            source: &self.source,
            events: &self.events,
            reveal_controls: &self.reveal_controls,
        }
    }

    #[cfg(any(unix, windows))]
    pub(super) fn observation(&self) -> serde_json::Value {
        serde_json::json!({
            "owner_id":self.owner_id, "component_id":self.component_id,
            "clip_id":self.clip_id, "model_hash":self.model_hash,
            "asset_revision":self.asset_revision.to_string(),
            "seconds":self.seconds, "duration":self.clip.duration(),
            "previous_key_seconds":self.adjacent.previous, "next_key_seconds":self.adjacent.next,
        })
    }
}

pub(in crate::scene_editor) enum PreviewEdit {
    Start(String),
    Seek(String, f64),
    Step(String, PreviewKey),
    Source(String, PreviewSource),
    Clear,
}

/// Scene preview controls are independent of the component draft.
pub(in crate::scene_editor) fn controls(
    ui: &mut egui::Ui,
    component_id: &str,
    enabled: bool,
    active: Option<PreviewControls<'_>>,
    state_machine: Option<&AnimatorStateMachine>,
    assets: Option<&rot_assets::AssetStore>,
) -> Option<PreviewEdit> {
    let Some(active) = active else {
        return ui
            .add_enabled(enabled, egui::Button::new(Text::AnimationPreview.plain()))
            .clicked()
            .then(|| PreviewEdit::Start(component_id.into()));
    };
    let reveal_controls = active.reveal_controls.replace(false);
    let source = state_machine.and_then(|machine| {
        ui.add_enabled_ui(enabled, |ui| {
            preview_source_picker(ui, active.source, machine, assets)
        })
        .inner
    });
    let mut seconds = f64::from(active.seconds);
    let range = 0.0..=f64::from(active.duration);
    let sliding =
        ui_kit::property_row_with_label(ui, Text::AnimationPreviewTime.plain(), |ui, label| {
            ui.spacing_mut().slider_width = ui.available_width().max(28.0);
            let response = ui
                .add_enabled(
                    enabled,
                    egui::Slider::new(&mut seconds, range.clone())
                        .handle_shape(egui::style::HandleShape::Circle)
                        .smart_aim(false)
                        .show_value(false),
                )
                .labelled_by(label);
            paint_event_marks(ui, &response, active.events);
            response
        });
    let typing =
        ui_kit::property_row_with_label(ui, Text::AnimationPreviewSeconds.plain(), |ui, label| {
            ui.add_enabled(
                enabled,
                egui::DragValue::new(&mut seconds)
                    .range(range)
                    .speed(0.01)
                    .max_decimals(6),
            )
            .labelled_by(label)
        });
    let key_row = ui.horizontal_wrapped(|ui| {
        let previous = ui.add_enabled(
            enabled && active.adjacent.previous.is_some(),
            egui::Button::new(Text::AnimationPreviewPreviousKey.plain()),
        );
        let next = ui.add_enabled(
            enabled && active.adjacent.next.is_some(),
            egui::Button::new(Text::AnimationPreviewNextKey.plain()),
        );
        let exit = ui.button(Text::AnimationPreviewExit.plain());
        for response in [&previous, &next, &exit] {
            if response.gained_focus() {
                response.scroll_to_me(None);
            }
        }
        (previous.clicked(), next.clicked(), exit.clicked())
    });
    if reveal_controls {
        ui.scroll_to_rect(
            sliding.rect.union(typing.rect).union(key_row.response.rect),
            None,
        );
    }
    let keys = key_row.inner;
    if keys.2 {
        Some(PreviewEdit::Clear)
    } else if keys.0 || keys.1 {
        let key = if keys.0 {
            PreviewKey::Previous
        } else {
            PreviewKey::Next
        };
        Some(PreviewEdit::Step(component_id.into(), key))
    } else if let Some(source) = source {
        Some(PreviewEdit::Source(component_id.into(), source))
    } else if sliding.changed() || typing.changed() {
        Some(PreviewEdit::Seek(component_id.into(), seconds))
    } else {
        None
    }
}

fn preview_source_picker(
    ui: &mut egui::Ui,
    source: &PreviewSource,
    machine: &AnimatorStateMachine,
    assets: Option<&rot_assets::AssetStore>,
) -> Option<PreviewSource> {
    let active_state = match source {
        PreviewSource::Binding => None,
        PreviewSource::State { name, .. } => Some(name.as_str()),
    };
    let model_clip = Text::AnimatorPreviewModelClip.plain();
    let mut selected = None;
    picker(
        ui,
        "preview_state",
        Text::AnimatorPreviewState,
        active_state.unwrap_or(model_clip),
        |ui| {
            if option(ui, active_state.is_none(), model_clip) {
                if active_state.is_some() {
                    selected = Some(PreviewSource::Binding);
                }
                return true;
            }
            for state in &machine.states {
                let active = active_state == Some(state.name.as_str());
                if option(ui, active, &state.name) {
                    if !active {
                        selected = Some(PreviewSource::State {
                            name: state.name.clone(),
                            child: state
                                .blend
                                .as_ref()
                                .and_then(|blend| blend.children.first())
                                .map(|child| child.clip.clone()),
                        });
                    }
                    return true;
                }
            }
            false
        },
    );
    if let PreviewSource::State {
        name,
        child: Some(id),
    } = source
    {
        let blend = machine
            .states
            .iter()
            .find(|state| state.name == *name)
            .and_then(|state| state.blend.as_ref());
        if let Some(blend) = blend {
            let display_name = |id: &str| {
                assets.and_then(|store| store.clip_owner(id)).map_or(
                    Text::AnimatorPreviewSourceUnavailable.plain(),
                    |(_, name)| name,
                )
            };
            picker(
                ui,
                "preview_child",
                Text::AnimatorPreviewChild,
                display_name(id),
                |ui| {
                    let mut shown = std::collections::BTreeSet::new();
                    for child in &blend.children {
                        if shown.insert(&child.clip)
                            && option(ui, child.clip == *id, display_name(&child.clip))
                        {
                            if child.clip != *id {
                                selected = Some(PreviewSource::State {
                                    name: name.clone(),
                                    child: Some(child.clip.clone()),
                                });
                            }
                            return true;
                        }
                    }
                    false
                },
            );
        }
    }
    selected
}

fn paint_event_marks(ui: &egui::Ui, response: &egui::Response, events: &[AnimatorEvent]) {
    if events.is_empty() || !ui.is_rect_visible(response.rect) {
        return;
    }
    // egui's circular slider knob insets both endpoints by its radius.
    let radius = response.rect.height() / 2.5;
    let range = response.rect.x_range().shrink(radius);
    let bottom = response.rect.bottom();
    let stroke = egui::Stroke::new(
        ui_kit::tokens::SPACE_XXS,
        ui.visuals().selection.stroke.color,
    );
    let mut hovered = Vec::new();
    let pointer = response.hover_pos();
    for event in events {
        let x = egui::lerp(range, event.time);
        ui.painter()
            .vline(x, bottom - ui_kit::tokens::SPACE_XS..=bottom, stroke);
        if pointer.is_some_and(|pos| (pos.x - x).abs() <= ui_kit::tokens::SPACE_XS) {
            hovered.push(event.name.as_str());
        }
    }
    if !hovered.is_empty() {
        response.clone().on_hover_text(hovered.join("\n"));
    }
}

impl ComponentWorkspace {
    pub(super) fn current_animation_preview(&self) -> Option<&AnimationPreview> {
        self.animation_preview
            .as_ref()
            .filter(|preview| preview.matches(self))
    }

    pub(super) fn clear_animation_preview(&mut self) -> bool {
        if self.animation_preview.take().is_none() {
            return false;
        }
        #[cfg(any(unix, windows))]
        self.invalidate_display_capture();
        true
    }

    pub(super) fn validate_animation_preview(&mut self) {
        if self.current_animation_preview().is_none() || self.runtime.in_play_mode() {
            self.clear_animation_preview();
        }
    }

    fn animation_preview_available(&self) -> Result<(), Error> {
        if self.runtime.in_play_mode() {
            return Err((
                "play_active",
                "Stop Play before previewing an Animator.".into(),
            ));
        }
        if self.authored_edit_pending() || self.ai_transition_pending() {
            return Err((
                "drafts_pending",
                "Finish the pending edit before previewing an Animator.".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn step_animation_preview_key(
        &mut self,
        owner: &str,
        component: &str,
        key: PreviewKey,
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        let preview = self
            .current_animation_preview()
            .filter(|preview| preview.owner_id == owner && preview.component_id == component)
            .ok_or((
                "stale_preview",
                "Open the exact Animator preview before stepping keys.".into(),
            ))?;
        let Some(seconds) = preview.adjacent.get(key) else {
            return Ok(false);
        };
        self.seek_animation_preview_ready(owner, component, f64::from(seconds))
    }

    pub(super) fn seek_animation_preview(
        &mut self,
        owner: &str,
        component: &str,
        seconds: f64,
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        self.seek_animation_preview_ready(owner, component, seconds)
    }

    fn seek_animation_preview_ready(
        &mut self,
        owner: &str,
        component: &str,
        seconds: f64,
    ) -> Result<bool, Error> {
        let changed = if self
            .current_animation_preview()
            .is_some_and(|preview| preview.owner_id == owner && preview.component_id == component)
        {
            self.animation_preview
                .as_mut()
                .expect("current preview")
                .seek(seconds)?
        } else {
            let mut preview =
                AnimationPreview::prepare(self, owner, component, PreviewSource::Binding)?;
            preview.seek(seconds)?;
            self.animation_preview = Some(preview);
            self.collider_tool.exit();
            true
        };
        if changed {
            #[cfg(any(unix, windows))]
            self.invalidate_display_capture();
        }
        Ok(changed)
    }

    fn set_animation_preview_source(
        &mut self,
        owner: &str,
        component: &str,
        source: PreviewSource,
    ) -> Result<bool, Error> {
        self.animation_preview_available()?;
        let active = self
            .current_animation_preview()
            .filter(|preview| preview.owner_id == owner && preview.component_id == component)
            .ok_or((
                "stale_preview",
                Text::AnimatorPreviewSourceUnavailable.plain().into(),
            ))?;
        if active.source == source {
            return Ok(false);
        }
        let phase = if active.clip.duration() > 0.0 {
            f64::from(active.seconds) / f64::from(active.clip.duration())
        } else {
            0.0
        };
        let mut preview = AnimationPreview::prepare(self, owner, component, source)?;
        preview.seek(phase * f64::from(preview.clip.duration()))?;
        self.animation_preview = Some(preview);
        #[cfg(any(unix, windows))]
        self.invalidate_display_capture();
        Ok(true)
    }

    pub(super) fn apply_animation_preview_ui(&mut self, owner: &str, edit: PreviewEdit) {
        let result = match edit {
            PreviewEdit::Start(component) => {
                let result = self.seek_animation_preview(owner, &component, 0.0);
                if let Some(preview) = self.animation_preview.as_ref().filter(|_| result.is_ok()) {
                    preview.reveal_controls.set(true);
                }
                result
            }
            PreviewEdit::Seek(component, seconds) => {
                self.seek_animation_preview(owner, &component, seconds)
            }
            PreviewEdit::Step(component, key) => {
                self.step_animation_preview_key(owner, &component, key)
            }
            PreviewEdit::Source(component, source) => {
                self.set_animation_preview_source(owner, &component, source)
            }
            PreviewEdit::Clear => {
                self.clear_animation_preview();
                return;
            }
        };
        self.error = result.err().map(|(_, error)| error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn animator_preview_source_selects_only_shared_and_selected_clip_events() {
        let machine: AnimatorStateMachine = serde_json::from_value(json!({
            "entry_state":"Locomotion",
            "parameters":{"speed":{"type":"float","default":0}},
            "states":[
                {"name":"Locomotion","blend":{"parameter":"speed","children":[
                    {"clip":"walk","threshold":0}, {"clip":"run","threshold":1}
                ]},"events":[
                    {"time":0.25,"name":"shared"},
                    {"time":0.5,"name":"step","clip":"walk"},
                    {"time":0.75,"name":"sprint","clip":"run"}
                ]},
                {"name":"Jump","clip":"jump","events":[{"time":0,"name":"takeoff"}]}
            ]
        }))
        .unwrap();
        let state = |name: &str, child: Option<&str>| PreviewSource::State {
            name: name.into(),
            child: child.map(str::to_owned),
        };
        for (source, expected_clip, expected_events) in [
            (PreviewSource::Binding, "base", vec![]),
            (
                state("Locomotion", Some("walk")),
                "walk",
                vec!["shared", "step"],
            ),
            (
                state("Locomotion", Some("run")),
                "run",
                vec!["shared", "sprint"],
            ),
            (state("Jump", None), "jump", vec!["takeoff"]),
        ] {
            let (clip, events) = source.resolve("base", Some(&machine)).unwrap();
            assert_eq!(clip, expected_clip);
            assert_eq!(
                events
                    .iter()
                    .map(|event| event.name.as_str())
                    .collect::<Vec<_>>(),
                expected_events
            );
        }
        assert!(state("Locomotion", Some("jump"))
            .resolve("base", Some(&machine))
            .is_none());
    }

    #[test]
    fn adjacent_source_keys_are_strict_across_uneven_tracks() {
        let clip = Clip::decode(
            &serde_json::to_vec(&json!({
                "format":"rot-clip","version":1,"duration":8,
                "tracks":[
                    {"node":"Arm","property":"translation","interpolation":"linear",
                        "times":[1,3,7],"values":[[0,0,0],[1,0,0],[2,0,0]]},
                    {"node":"Arm","property":"rotation","interpolation":"step",
                        "times":[2,3,4,6],"values":[[0,0,0,1],[0,0,1,0],[0,0,0,1],[0,0,1,0]]}
                ]
            }))
            .unwrap(),
        )
        .unwrap();
        for (seconds, previous, next) in [
            (0., None, Some(1.)),
            (1., None, Some(2.)),
            (2.5, Some(2.), Some(3.)),
            (3., Some(2.), Some(4.)),
            (5., Some(4.), Some(6.)),
            (7., Some(6.), None),
            (8., Some(7.), None),
        ] {
            assert_eq!(
                AdjacentKeys::at(&clip, seconds),
                AdjacentKeys { previous, next }
            );
        }
    }
}
