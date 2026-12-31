//! Live inspection and editing of the running/paused Play snapshot (`Play Values`).
use super::component_inspector::{self, TransformEdit};
use super::component_workspace::{
    component_audio,
    component_declared_properties::Metadata,
    component_game_ui, component_particles,
    editor_scripts::{canvas, EditorScripts},
    viewport_transform::PointerRelease,
};
use crate::behavior_worker::{Frame, RunKey};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_behavior::{LiveAnimatorParamPatch, LiveComponentPatch, RuntimeParamValue};
use rot_scene::component_scene::{CameraView, Component, ObjectNode, TransformLens};
use rot_scene::{PropertyValue, StateValue, Transform};
use std::collections::{BTreeMap, HashSet};

#[derive(Default)]
pub(super) struct LiveInspectorState {
    run_key: Option<RunKey>,
    selection: Vec<String>,
    scrub: Option<LiveTransformScrub>,
    release_suppress: PointerRelease,
    text_draft: Option<(String, String, String)>,
}

struct LiveTransformScrub {
    originals: Vec<(String, Transform)>,
    current: Vec<(String, Transform)>,
}

impl LiveInspectorState {
    #[cfg(any(target_os = "linux", windows))]
    pub(super) fn has_pending_edit(&self, key: RunKey) -> bool {
        self.run_key == Some(key) && (self.scrub.is_some() || self.text_draft.is_some())
    }

    pub(super) fn reset(&mut self) {
        self.run_key = None;
        self.selection.clear();
        self.scrub = None;
        self.release_suppress = PointerRelease::Idle;
        self.text_draft = None;
    }

    fn sync_context(&mut self, key: RunKey, selection: &HashSet<String>) {
        let mut sorted: Vec<String> = selection.iter().cloned().collect();
        sorted.sort();
        if self.run_key != Some(key) || self.selection != sorted {
            self.run_key = Some(key);
            self.selection = sorted;
            self.scrub = None;
            self.release_suppress = PointerRelease::Idle;
            self.text_draft = None;
        }
    }
}

#[derive(Default)]
pub(super) struct LiveOutcome {
    pub patch: Option<LiveComponentPatch>,
    /// Apply to Scene was pressed, for every object shown.
    pub apply_to_scene: bool,
}

#[cfg(test)]
fn axes(transform: &Transform) -> [[f32; 3]; 3] {
    [
        transform.translation,
        transform.rotation.map(f32::to_degrees),
        transform.scale,
    ]
}

#[cfg(test)]
pub(super) fn frame_transform_values(
    frame: &Frame,
    selection: &HashSet<String>,
) -> Option<[[Option<f32>; 3]; 3]> {
    if let (Some(scene), Some(transforms)) = (
        frame.component_scene.as_deref(),
        frame.component_transforms.as_deref(),
    ) {
        let mut selected = scene
            .objects
            .iter()
            .enumerate()
            .filter(|(_, object)| selection.contains(&object.id))
            .map(|(index, object)| transforms.get(index).unwrap_or(&object.transform));
        let mut values = axes(selected.next()?).map(|vector| vector.map(Some));
        let mut represented = 1;
        for transform in selected {
            represented += 1;
            for (row, vector) in values.iter_mut().zip(axes(transform)) {
                for (common, value) in row.iter_mut().zip(vector) {
                    if *common != Some(value) {
                        *common = None;
                    }
                }
            }
        }
        (represented == selection.len()).then_some(values)
    } else {
        None
    }
}

/// Where the running scene has the object that the open scene has at
/// `index`. The places differ once the game destroys an object before it.
fn live_index(frame: &Frame, index: usize, id: &str) -> Option<usize> {
    let objects = &frame.component_scene.as_deref()?.objects;
    if objects.get(index).is_some_and(|object| object.id == id) {
        return Some(index);
    }
    objects.iter().position(|object| object.id == id)
}

/// Reconstruct the effective live `ObjectNode` from the published worker frame + visual overrides.
pub(super) fn effective_live_object(frame: &Frame, index: usize) -> Option<ObjectNode> {
    let scene = frame.component_scene.as_deref()?;
    let mut object = scene.objects.get(index)?.clone();
    if let Some(transform) = frame
        .component_transforms
        .as_deref()
        .and_then(|transforms| transforms.get(index))
    {
        object.transform = transform.clone();
    }
    if let Some(overrides) = frame.component_visual_overrides.as_deref() {
        if let Some(&enabled) = overrides.object_enabled.get(&index) {
            object.enabled = enabled;
        }
        for component in &mut object.components {
            match &mut component.kind {
                Component::Light {
                    color,
                    intensity,
                    affects_layers,
                    light_shafts,
                    kind,
                    ..
                } => {
                    if let Some(ov) = overrides.lights.get(&component.id) {
                        if let Some(v) = ov.intensity {
                            *intensity = v;
                        }
                        if let Some(c) = ov.color {
                            *color = c;
                        }
                        if let Some(layers) = ov.affects_layers {
                            *affects_layers = layers;
                        }
                        if let Some(on) = ov.light_shafts {
                            *light_shafts = on;
                        }
                        if ov.shapes() {
                            *kind = ov.shape(kind);
                        }
                        if let Some(e) = ov.enabled {
                            component.enabled = e;
                        }
                    }
                }
                Component::MeshRenderer { tint, .. } => {
                    if let Some(ov) = overrides.meshes.get(&component.id) {
                        if let Some(c) = ov.tint {
                            *tint = c;
                        }
                        if let Some(e) = ov.enabled {
                            component.enabled = e;
                        }
                    }
                }
                Component::Camera {
                    view: CameraView::Transform(TransformLens::Perspective(lens)),
                    ..
                } => {
                    if let Some(&fov) = overrides.camera_fovs.get(&component.id) {
                        lens.vertical_fov_degrees = fov;
                    }
                }
                Component::UiText(value) => {
                    if let Some(change) = overrides.ui.get(&component.id) {
                        if let Some(text) = &change.text {
                            value.text = text.to_string();
                        }
                        if let Some(color) = change.color {
                            value.color = color;
                        }
                    }
                }
                Component::UiButton(value) => {
                    if let Some(interactable) = overrides
                        .ui
                        .get(&component.id)
                        .and_then(|change| change.interactable)
                    {
                        value.interactable = interactable;
                    }
                }
                Component::UiDropdown(value) => {
                    if let Some(change) = overrides.ui.get(&component.id) {
                        if let Some(interactable) = change.interactable {
                            value.interactable = interactable;
                        }
                        if let Some(options) = &change.options {
                            value.options = options.to_vec();
                        }
                        if let Some(current) = change.value {
                            let last = value.options.len().saturating_sub(1) as f32;
                            value.value = current.clamp(0.0, last) as u32;
                        }
                    }
                }
                Component::UiToggle(value) => {
                    if let Some(change) = overrides.ui.get(&component.id) {
                        if let Some(interactable) = change.interactable {
                            value.interactable = interactable;
                        }
                        if let Some(current) = change.value {
                            value.is_on = current >= 0.5;
                        }
                    }
                }
                Component::UiSlider(value) => {
                    if let Some(change) = overrides.ui.get(&component.id) {
                        if let Some(interactable) = change.interactable {
                            value.interactable = interactable;
                        }
                        if let Some(current) = change.value {
                            value.value = value.clamp(current);
                        }
                    }
                }
                Component::UiInputField(value) => {
                    if let Some(change) = overrides.ui.get(&component.id) {
                        if let Some(interactable) = change.interactable {
                            value.interactable = interactable;
                        }
                        if let Some(text) = &change.text {
                            value.text = text.to_string();
                        }
                    }
                }
                Component::UiImage(value) => {
                    if let Some(change) = overrides.ui.get(&component.id) {
                        if let Some(fill) = change.fill {
                            value.fill = fill;
                        }
                        if let Some(color) = change.color {
                            value.color = color;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(sprites) = frame.component_sprite_states.as_deref() {
        for component in &mut object.components {
            if let Component::SpriteRenderer(sprite) = &mut component.kind {
                if let Some(live) = sprites.get(&component.id) {
                    sprite.frame = live.frame;
                }
            }
        }
    }
    if let Some(sources) = &frame.audio_sources {
        for component in &mut object.components {
            if let Component::AudioSource(source) = &mut component.kind {
                if let Some(live) = sources.get(&component.id) {
                    source.volume = live.volume;
                    source.pitch = live.pitch;
                    source.looping = live.looping;
                }
            }
        }
    }
    Some(object)
}

/// Merge live Play values onto the authored `ObjectNode`, preserving authored provenance.
pub(super) fn merge_live_into_authored(authored: &ObjectNode, live: &ObjectNode) -> ObjectNode {
    let mut merged = authored.clone();
    merged.transform = live.transform.clone();
    merged.enabled = live.enabled;
    for auth_comp in &mut merged.components {
        let Some(live_comp) = live.components.iter().find(|c| c.id == auth_comp.id) else {
            continue;
        };
        match (&mut auth_comp.kind, &live_comp.kind) {
            (Component::Light { .. }, Component::Light { .. })
            | (Component::MeshRenderer { .. }, Component::MeshRenderer { .. })
            | (Component::Foliage(_), Component::Foliage(_))
            | (Component::Camera { .. }, Component::Camera { .. })
            | (Component::Collider { .. }, Component::Collider { .. })
            | (Component::RigidBody { .. }, Component::RigidBody { .. })
            | (Component::Joint { .. }, Component::Joint { .. })
            | (Component::CharacterController { .. }, Component::CharacterController { .. })
            | (Component::Skin { .. }, Component::Skin { .. })
            | (Component::ParticleSystem(_), Component::ParticleSystem(_))
            | (Component::Tilemap(_), Component::Tilemap(_))
            | (Component::Water(_), Component::Water(_))
            | (Component::Decal(_), Component::Decal(_))
            | (Component::LensFlare(_), Component::LensFlare(_))
            | (Component::Light2d(_), Component::Light2d(_))
            | (Component::LineRenderer(_), Component::LineRenderer(_))
            | (Component::TrailRenderer(_), Component::TrailRenderer(_))
            | (Component::TwoBoneIk(_), Component::TwoBoneIk(_))
            | (Component::LookAt(_), Component::LookAt(_))
            | (Component::Vehicle(_), Component::Vehicle(_))
            | (Component::AudioSource(_), Component::AudioSource(_))
            | (Component::AudioListener, Component::AudioListener)
            | (Component::KeepAcrossScenes, Component::KeepAcrossScenes)
            | (Component::AudioReverbZone(_), Component::AudioReverbZone(_))
            | (Component::PostProcessVolume(_), Component::PostProcessVolume(_))
            | (Component::CameraArea(_), Component::CameraArea(_))
            | (Component::ForceVolume(_), Component::ForceVolume(_))
            | (Component::WindZone(_), Component::WindZone(_))
            | (Component::Breakable(_), Component::Breakable(_))
            | (Component::AnimationPlayer(_), Component::AnimationPlayer(_))
            | (Component::Path(_), Component::Path(_))
            | (Component::PathMesh(_), Component::PathMesh(_))
            | (Component::TargetGroup(_), Component::TargetGroup(_))
            | (Component::WorldPart(_), Component::WorldPart(_))
            | (Component::UiCanvas(_), Component::UiCanvas(_))
            | (Component::UiRect(_), Component::UiRect(_))
            | (Component::UiText(_), Component::UiText(_))
            | (Component::UiButton(_), Component::UiButton(_))
            | (Component::UiSlider(_), Component::UiSlider(_))
            | (Component::UiToggle(_), Component::UiToggle(_))
            | (Component::UiInputField(_), Component::UiInputField(_))
            | (Component::UiLayout(_), Component::UiLayout(_))
            | (Component::UiDropdown(_), Component::UiDropdown(_))
            | (Component::UiOnScreenControl(_), Component::UiOnScreenControl(_))
            | (Component::NavAgent(_), Component::NavAgent(_))
            | (Component::NavLink(_), Component::NavLink(_))
            | (Component::NavArea(_), Component::NavArea(_))
            | (Component::NavObstacle(_), Component::NavObstacle(_))
            | (Component::NetSync(_), Component::NetSync(_))
            | (Component::Timeline(_), Component::Timeline(_))
            | (Component::UiImage(_), Component::UiImage(_)) => {
                auth_comp.enabled = live_comp.enabled;
                auth_comp.kind = live_comp.kind.clone();
            }
            // The live cell is where an animation happens to be; Apply keeps
            // the authored Frame, the cell shown before Play starts.
            (Component::SpriteRenderer(auth), Component::SpriteRenderer(live)) => {
                let frame = auth.frame;
                auth_comp.enabled = live_comp.enabled;
                *auth = live.clone();
                auth.frame = frame;
            }
            (
                Component::Script {
                    binding: auth_b, ..
                },
                Component::Script {
                    binding: live_b, ..
                },
            ) => {
                auth_b.properties.clone_from(&live_b.properties);
            }
            (
                Component::Animator {
                    binding: auth_b,
                    playback_speed: auth_s,
                    ..
                },
                Component::Animator {
                    binding: live_b,
                    playback_speed: live_s,
                    ..
                },
            ) => {
                auth_b.looping = live_b.looping;
                *auth_s = *live_s;
            }
            _ => {}
        }
    }
    merged
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut egui::Ui,
    frame: Option<&Frame>,
    selection: &HashSet<String>,
    selected_index: Option<usize>,
    authored: Option<&ObjectNode>,
    runtime: Option<usize>,
    assets: Option<&rot_assets::AssetStore>,
    layers: &rot_scene::sorting_layers::SortingLayers,
    (scripts, declared): (&EditorScripts, &BTreeMap<String, Metadata>),
    state: &mut LiveInspectorState,
) -> LiveOutcome {
    let mut outcome = LiveOutcome::default();
    // An object only the game has: shown read-only, with no Apply to Scene.
    let runtime = frame
        .zip(runtime)
        .filter(|_| authored.is_none() && selection.len() == 1)
        .and_then(|(frame, index)| effective_live_object(frame, index))
        .filter(|live| selection.contains(&live.id));
    if let Some(object) = authored {
        ui.add(egui::Label::new(&object.name).truncate())
            .on_hover_text(&object.name);
    } else if let Some(object) = &runtime {
        let name = if object.name.trim().is_empty() {
            &object.id
        } else {
            &object.name
        };
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(name).truncate())
                .on_hover_text(name);
            ui.weak(Text::HierarchyRuntimeTag.plain())
                .on_hover_text(Text::HierarchyRuntimeTip.plain());
        });
    } else if selection.len() > 1 {
        ui.label(format!(
            "{} {}",
            selection.len(),
            Text::ComponentObjectsSelected.plain()
        ));
    }
    if selection.is_empty() {
        state.reset();
        return outcome;
    }
    let Some(frame) = frame else {
        ui.label(Text::ComponentWaitingForPlayFrame.plain());
        return outcome;
    };
    state.sync_context(frame.key, selection);

    let read_only = runtime.is_some();
    let live_object = selected_index
        .zip(authored)
        .and_then(|(index, object)| live_index(frame, index, &object.id))
        .and_then(|index| effective_live_object(frame, index))
        .or(runtime);
    let merged_for_scene = authored
        .zip(live_object.as_ref())
        .map(|(auth, live)| merge_live_into_authored(auth, live));
    let differs_from_scene = authored
        .zip(merged_for_scene.as_ref())
        .is_some_and(|(auth, merged)| auth != merged);

    ui.horizontal_wrapped(|ui| {
        ui.small(format!(
            "{} {}",
            Text::ComponentPlayTick.plain(),
            frame.tick
        ));
        // Several objects are compared when they are applied, not each frame.
        let several = selection.len() > 1;
        if merged_for_scene.is_some() || several {
            let button = egui::Button::new(Text::ComponentApplyToScene.plain());
            outcome.apply_to_scene |= ui
                .add_enabled(differs_from_scene || several, button)
                .on_hover_text(Text::ComponentApplyToSceneHint.plain())
                .clicked();
        }
    });

    let mut patch = LiveComponentPatch::default();
    let mut patch_dirty = false;
    if read_only {
        ui.disable();
    }

    if let Some(mut live) = live_object.clone() {
        let mut enabled = live.enabled;
        if ui
            .checkbox(&mut enabled, Text::ComponentEnabled.plain())
            .changed()
        {
            patch.object_enabled.insert(live.id.clone(), enabled);
            patch_dirty = true;
        }
        let edited_transforms = live_transform_section(ui, std::slice::from_mut(&mut live), state);
        for (id, xform) in edited_transforms {
            patch.transforms.insert(id, xform);
            patch_dirty = true;
        }

        let fitted_axes = component_game_ui::fitted_axes(
            &live,
            frame
                .component_scene
                .as_deref()
                .map_or(&[], |scene| scene.objects.as_slice()),
        );
        for component in &mut live.components {
            let comp_id = component.id.clone();
            ui.push_id(("live_component", &comp_id), |ui| {
                let heading = component_inspector::component_label(&component.kind).plain();
                let collapsible_open = matches!(
                    component.kind,
                    Component::Light { .. }
                        | Component::MeshRenderer { .. }
                        | Component::Camera { .. }
                        | Component::Animator { .. }
                        | Component::Script { .. }
                        | Component::Collider { .. }
                        | Component::RigidBody { .. }
                        | Component::Joint { .. }
                        | Component::CharacterController { .. }
                        | Component::Skin { .. }
                        | Component::ParticleSystem(_)
                        | Component::SpriteRenderer(_) | Component::Tilemap(_) | Component::Water(_) | Component::Decal(_) | Component::LensFlare(_) | Component::Light2d(_) | Component::LineRenderer(_) | Component::TrailRenderer(_) | Component::TwoBoneIk(_) | Component::LookAt(_) | Component::Vehicle(_) | Component::AudioSource(_) | Component::AudioListener | Component::KeepAcrossScenes
                        | Component::UiCanvas(_) | Component::UiRect(_) | Component::UiText(_) | Component::UiImage(_) | Component::UiButton(_) | Component::UiSlider(_) | Component::UiToggle(_) | Component::UiInputField(_) | Component::NavAgent(_) | Component::NavLink(_) | Component::NavArea(_) | Component::NavObstacle(_) | Component::AiController(_) | Component::BehaviorTree(_) | Component::NetSync(_) | Component::Timeline(_) | Component::UiLayout(_) | Component::UiDropdown(_) | Component::UiOnScreenControl(_)
                );
                // A script added it to this object in Play: shown read-only,
                // as an object the game created is.
                let added = rot_behavior::is_added_component(&comp_id)
                    && authored.is_some_and(|object| {
                        object.components.iter().all(|part| part.id != comp_id)
                    });
                if !collapsible_open && !added {
                    return;
                }
                let mut before_comp = component.clone();
                let mut card = ui_kit::inspector_card(ui).begin(ui);
                card.content_ui.set_min_width(card.content_ui.available_width());
                let title = if added {
                    format!("{heading} · {}", Text::HierarchyRuntimeTag.plain())
                } else {
                    heading.to_owned()
                };
                let header = egui::CollapsingHeader::new(egui::RichText::new(title).strong())
                    .id_salt(("live_header", &component.id))
                    .default_open(true)
                    .show_unindented(&mut card.content_ui, |ui| {
                        if added {
                            ui.disable();
                        }
                        let supports_toggle = matches!(
                            component.kind,
                            Component::Light { .. }
                                | Component::MeshRenderer { .. }
                                | Component::Foliage(_)
                                | Component::Camera { .. }
                                | Component::Collider { .. }
                                | Component::RigidBody { .. }
                                | Component::Joint { .. }
                                | Component::CharacterController { .. }
                                | Component::Skin { .. }
                                | Component::ParticleSystem(_)
                                | Component::SpriteRenderer(_) | Component::Tilemap(_) | Component::Water(_) | Component::Decal(_) | Component::LensFlare(_) | Component::Light2d(_) | Component::LineRenderer(_) | Component::TrailRenderer(_) | Component::TwoBoneIk(_) | Component::LookAt(_) | Component::Vehicle(_) | Component::AudioSource(_) | Component::AudioListener | Component::KeepAcrossScenes
                        | Component::UiCanvas(_) | Component::UiRect(_) | Component::UiText(_) | Component::UiImage(_) | Component::UiButton(_) | Component::UiSlider(_) | Component::UiToggle(_) | Component::UiInputField(_) | Component::NavAgent(_) | Component::NavLink(_) | Component::NavArea(_) | Component::NavObstacle(_) | Component::AiController(_) | Component::BehaviorTree(_) | Component::NetSync(_) | Component::Timeline(_) | Component::UiLayout(_) | Component::UiDropdown(_) | Component::UiOnScreenControl(_)
                        );
                        if supports_toggle {
                            ui.checkbox(
                                &mut component.enabled,
                                format!("{} {heading}", Text::ComponentEnable.plain()),
                            );
                        }
                        match &mut component.kind {
                            Component::Foliage(foliage) => {
                                ui_kit::property_row(ui, Text::FoliagePlacementCount.plain(), |ui| {
                                    ui.label(foliage.placements.len().to_string());
                                });
                            }
                            Component::ParticleSystem(system) => component_particles::fields(
                                ui,
                                system,
                                assets,
                                component_particles::Owner {
                                    object: &live.id,
                                    component: &comp_id,
                                    objects: frame.component_scene.as_deref().map_or(&[], |scene| scene.objects.as_slice()),
                                },
                                None,
                            ),
                            Component::SpriteRenderer(sprite) => component_game_ui::sprite_fields(ui, sprite, assets, layers),
                            Component::Tilemap(value) => crate::scene_editor::component_workspace::component_tilemap::fields(ui, value, assets, layers),
                            Component::Water(water) => crate::scene_editor::component_workspace::component_water::fields(ui, water, false),
                            Component::Decal(decal) => crate::scene_editor::component_workspace::component_decal::fields(ui, decal, assets, false, layers),
                            Component::Light2d(light) => crate::scene_editor::component_workspace::component_light_2d::fields(ui, light, layers),
                            Component::LensFlare(flare) => crate::scene_editor::component_workspace::component_lens_flare::fields(ui, flare, assets, false),
                            Component::LineRenderer(line) => crate::scene_editor::component_workspace::component_ribbons::line_fields(ui, line, assets),
                            Component::TrailRenderer(trail) => crate::scene_editor::component_workspace::component_ribbons::trail_fields(ui, trail, assets),
                            Component::TwoBoneIk(ik) => super::component_two_bone_ik::fields(
                                ui,
                                ik,
                                &live.id,
                                &comp_id,
                                frame.component_scene.as_deref().map_or(&[], |scene| scene.objects.as_slice()),
                            ),
                            Component::LookAt(look) => super::component_look_at::fields(
                                ui,
                                look,
                                &live.id,
                                &comp_id,
                                frame.component_scene.as_deref().map_or(&[], |scene| scene.objects.as_slice()),
                            ),
                            Component::Vehicle(vehicle) => super::component_vehicle::fields(
                                ui,
                                vehicle,
                                &live.id,
                                &comp_id,
                                frame.component_scene.as_deref().map_or(&[], |scene| scene.objects.as_slice()),
                            ),
                            Component::AudioSource(source) => component_audio::values(ui, source),
                            Component::AudioListener
                            | Component::KeepAcrossScenes
                            | Component::AudioReverbZone(_)
                            | Component::PostProcessVolume(_)
                            | Component::CameraArea(_)
                            | Component::AnimationPlayer(_)
                            | Component::Path(_)
                            | Component::TargetGroup(_)
                            | Component::WorldPart(_) => {}
                            Component::PathMesh(mesh) => {
                                super::component_path_mesh::numbers(ui, mesh);
                            }
                            Component::ForceVolume(volume) => {
                                super::component_force_volume::fields(ui, volume);
                            }
                            Component::WindZone(zone) => {
                                super::component_wind_zone::fields(ui, zone);
                            }
                            Component::Breakable(breakable) => {
                                super::component_breakable::numbers(ui, breakable);
                            }
                            Component::UiCanvas(value) => component_game_ui::canvas_fields(ui, value, None),
                            Component::UiRect(value) => component_game_ui::rect_fields(
                                ui,
                                value,
                                fitted_axes,
                                &live.id,
                                frame.component_scene.as_deref().map_or(&[], |scene| scene.objects.as_slice()),
                            ),
                            Component::UiText(value) => component_game_ui::text_fields(ui, value),
                            Component::UiImage(value) => component_game_ui::image_play_fields(ui, value),
                            Component::UiButton(value) => component_game_ui::button_fields(ui, value),
                            Component::UiSlider(value) => component_game_ui::slider_fields(ui, value),
                            Component::UiToggle(value) => component_game_ui::toggle_fields(ui, value),
                            Component::UiInputField(value) => component_game_ui::input_fields(ui, value),
                            Component::UiLayout(value) => component_game_ui::layout_fields(ui, value),
                            Component::UiDropdown(value) => component_game_ui::dropdown_fields(ui, value),
                            Component::UiOnScreenControl(value) => crate::scene_editor::component_workspace::component_on_screen::fields(
                                ui,
                                value,
                                &live.id,
                                frame.component_scene.as_deref().map_or(&[], |scene| scene.objects.as_slice()),
                                None,
                            ),
                            Component::NavLink(value) => crate::scene_editor::component_workspace::component_navigation::link_fields(ui, value),
                            Component::NavArea(value) => crate::scene_editor::component_workspace::component_navigation::area_fields(ui, value),
                            Component::NavObstacle(value) => crate::scene_editor::component_workspace::component_navigation::obstacle_fields(ui, value),
                            Component::NavAgent(value) => crate::scene_editor::component_workspace::component_navigation::agent_fields(ui, value),
                            Component::AiController(controller) => super::component_ai_controller::play_values(
                                ui, controller, frame.ai_controller_state(&comp_id),
                            ),
                            Component::BehaviorTree(tree) => super::component_behavior_tree::play_values(
                                ui, tree, frame.behavior_tree_state(&comp_id),
                            ),
                            Component::NetSync(value) => {
                                use crate::scene_editor::component_workspace::component_net_sync;
                                component_net_sync::fields(ui, value);
                                let owner = frame.net_owners.as_deref().and_then(|owners| owners.get(&live.id).copied());
                                component_net_sync::owner_row(ui, owner);
                            }
                            Component::Timeline(value) => crate::scene_editor::component_workspace::component_timeline::timeline_play_fields(ui, value),

                            Component::Collider { friction, bounciness, material, .. } => {
                                // A Physics Material file sets these; edit the file instead.
                                ui.add_enabled_ui(material.is_none(), |ui| {
                                    component_inspector::collider_material_fields(ui, friction, bounciness);
                                });
                            }
                            Component::Light {
                                color,
                                intensity,
                                kind,
                                ..
                            } => {
                                component_inspector::light_fields(ui, color, intensity, kind);
                            }
                            Component::MeshRenderer { tint, .. } => {
                                ui_kit::property_row_with_label(
                                    ui,
                                    Text::ComponentTint.plain(),
                                    |ui, label| {
                                        let mut color = *tint;
                                        if ui
                                            .color_edit_button_rgba_unmultiplied(&mut color)
                                            .labelled_by(label)
                                            .changed()
                                        {
                                            *tint = color;
                                        }
                                    },
                                );
                            }
                            Component::Camera { view, priority, .. } => {
                                component_inspector::camera_priority_field(ui, priority);
                                if matches!(view, CameraView::Transform(_)) {
                                    component_inspector::transform_camera_fields(ui, view);
                                }
                            }
                            Component::Animator {
                                binding,
                                playback_speed,
                                state_machine,
                                ..
                            } => {
                                if state_machine.is_none() {
                                    ui.checkbox(&mut binding.looping, Text::Loop.plain());
                                }
                                ui_kit::property_row_with_label(
                                    ui,
                                    Text::AnimatorPlaybackSpeed.plain(),
                                    |ui, label| {
                                        let current = f64::from(*playback_speed);
                                        ui.add(
                                            egui::DragValue::new(playback_speed)
                                                .range(f32::from_bits(1)..=f32::MAX)
                                                .speed(0.01)
                                                .suffix("×")
                                                .custom_parser(move |input| {
                                                    input
                                                        .trim()
                                                        .parse::<f64>()
                                                        .ok()
                                                        .or_else(|| {
                                                            ui_kit::eval_number(input, Some(current))
                                                        })
                                                        .filter(|&speed| {
                                                            rot_scene::component_scene::valid_animator_playback_speed(speed as f32)
                                                        })
                                                }),
                                        )
                                        .labelled_by(label);
                                    },
                                );
                                if let Some(snap) = frame
                                    .component_animators
                                    .as_deref()
                                    .and_then(|snaps| snaps.iter().find(|s| s.component_id == comp_id))
                                    .filter(|snap| snap.has_state_machine)
                                {
                                    ui.separator();
                                    let status = if snap.is_transitioning {
                                        format!("{} (blending)", snap.current_state)
                                    } else {
                                        snap.current_state.clone()
                                    };
                                    ui_kit::property_row(
                                        ui,
                                        Text::AnimatorCurrentState.plain(),
                                        |ui| {
                                            ui.label(status);
                                        },
                                    );
                                    let progress = snap.normalized_time.fract().clamp(0.0, 1.0);
                                    ui.add(
                                        egui::ProgressBar::new(progress)
                                            .desired_height(12.0)
                                            .text(format!("{:.0}%", progress * 100.0)),
                                    );
                                    ui_kit::property_row(
                                        ui,
                                        Text::AnimatorPlayState.plain(),
                                        |ui| {
                                            egui::ComboBox::from_id_salt(("live_anim_state", &comp_id))
                                                .selected_text(&snap.current_state)
                                                .show_ui(ui, |ui| {
                                                    for state_name in &snap.states {
                                                        if ui
                                                            .selectable_label(
                                                                state_name == &snap.current_state,
                                                                state_name,
                                                            )
                                                            .clicked()
                                                        {
                                                            patch.animator_params.push(
                                                                LiveAnimatorParamPatch::PlayState {
                                                                    component_id: comp_id.clone(),
                                                                    state: state_name.clone(),
                                                                    crossfade: 0.25,
                                                                },
                                                            );
                                                            patch_dirty = true;
                                                            ui.close();
                                                        }
                                                    }
                                                });
                                        },
                                    );
                                    for (param_name, &param_val) in &snap.params {
                                        ui_kit::property_row(ui, param_name, |ui| match param_val {
                                            RuntimeParamValue::Bool(mut val) => {
                                                if ui.checkbox(&mut val, "").changed() {
                                                    patch.animator_params.push(
                                                        LiveAnimatorParamPatch::SetBool {
                                                            component_id: comp_id.clone(),
                                                            parameter: param_name.clone(),
                                                            value: val,
                                                        },
                                                    );
                                                    patch_dirty = true;
                                                }
                                            }
                                            RuntimeParamValue::Float(mut val) => {
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut val).speed(0.05),
                                                    )
                                                    .changed()
                                                {
                                                    patch.animator_params.push(
                                                        LiveAnimatorParamPatch::SetFloat {
                                                            component_id: comp_id.clone(),
                                                            parameter: param_name.clone(),
                                                            value: val,
                                                        },
                                                    );
                                                    patch_dirty = true;
                                                }
                                            }
                                            RuntimeParamValue::Int(mut val) => {
                                                if ui
                                                    .add(egui::DragValue::new(&mut val).speed(0.2))
                                                    .changed()
                                                {
                                                    patch.animator_params.push(
                                                        LiveAnimatorParamPatch::SetInt {
                                                            component_id: comp_id.clone(),
                                                            parameter: param_name.clone(),
                                                            value: val,
                                                        },
                                                    );
                                                    patch_dirty = true;
                                                }
                                            }
                                            RuntimeParamValue::Trigger(_) => {
                                                if ui
                                                    .button(Text::AnimatorFireTrigger.plain())
                                                    .clicked()
                                                {
                                                    patch.animator_params.push(
                                                        LiveAnimatorParamPatch::FireTrigger {
                                                            component_id: comp_id.clone(),
                                                            parameter: param_name.clone(),
                                                        },
                                                    );
                                                    patch_dirty = true;
                                                }
                                            }
                                        });
                                    }
                                }
                            }
                            Component::RigidBody {
                                body_type,
                                mass,
                                linear_damping,
                                angular_damping,
                                gravity_scale,
                                lock_translation,
                                lock_rotation,
                                ccd,
                                wind,
                            } => {
                                component_inspector::rigid_body_fields(
                                    ui,
                                    body_type,
                                    mass,
                                    linear_damping,
                                    angular_damping,
                                    gravity_scale,
                                    lock_translation,
                                    lock_rotation,
                                    ccd,
                                    wind,
                                );
                            }
                            Component::Joint {
                                kind,
                                connected_body,
                                anchor,
                                connected_anchor,
                                axis,
                                limits,
                                rest_length,
                                stiffness,
                                damping,
                                collide_connected,
                                motor,
                                break_force,
                                break_torque,
                            } => {
                                let scene_objects = frame
                                    .component_scene
                                    .as_deref()
                                    .map_or(&[][..], |scene| &scene.objects);
                                component_inspector::joint_fields(
                                    ui,
                                    &live.id,
                                    &comp_id,
                                    scene_objects,
                                    kind,
                                    connected_body,
                                    anchor,
                                    connected_anchor,
                                    axis,
                                    limits,
                                    rest_length,
                                    stiffness,
                                    damping,
                                    collide_connected,
                                    motor,
                                );
                                super::component_breakable::joint_limits(
                                    ui,
                                    break_force,
                                    break_torque,
                                );
                            }
                            Component::CharacterController {
                                radius,
                                height,
                                offset,
                                slope_limit_degrees,
                                step_height,
                                skin_width,
                                snap_to_ground,
                            } => {
                                component_inspector::character_controller_fields(
                                    ui,
                                    radius,
                                    height,
                                    offset,
                                    slope_limit_degrees,
                                    step_height,
                                    skin_width,
                                    snap_to_ground,
                                );
                            }
                            Component::Script { binding, .. } => {
                                let comp_id = component.id.clone();
                                for (name, value) in &mut binding.properties {
                                    edit_live_script_property(
                                        ui,
                                        &comp_id,
                                        name,
                                        value,
                                        &mut state.text_draft,
                                    );
                                }
                                // Play names the script by its own id; the
                                // scene's Script names the asset.
                                let source_id = authored
                                    .and_then(|object| {
                                        object.components.iter().find(|item| item.id == comp_id)
                                    })
                                    .and_then(|item| match &item.kind {
                                        Component::Script { binding, .. } => {
                                            Some(binding.source_id.clone())
                                        }
                                        _ => None,
                                    })
                                    .unwrap_or_else(|| binding.source_id.clone());
                                if let Some(info) =
                                    assets.and_then(|store| store.asset_info(&source_id))
                                {
                                    let section = canvas::Section {
                                        source: &info.source,
                                        object: &live.id,
                                        name: &live.name,
                                        component: &comp_id,
                                        declared: declared
                                            .get(&source_id)
                                            .and_then(|metadata| metadata.as_ref().as_ref().ok())
                                            .and_then(Option::as_ref),
                                        saved: &binding.properties,
                                    };
                                    canvas::inspector_drawings(ui, scripts, section);
                                }
                                if let Some(runtime_state) = frame.state.binding(&component.id) {
                                    if !runtime_state.is_empty() {
                                        ui.separator();
                                        for (name, value) in runtime_state {
                                            ui_kit::property_row(ui, name, |ui| {
                                                let text = match value {
                                                    StateValue::Bool(v) => v.to_string(),
                                                    StateValue::Number(v) => v.to_string(),
                                                    StateValue::Text(v) => v.clone(),
                                                    StateValue::Vec3([x, y, z]) => {
                                                        format!("{x}, {y}, {z}")
                                                    }
                                                };
                                                let response =
                                                    ui.add(egui::Label::new(&text).truncate());
                                                response.widget_info(|| {
                                                    egui::WidgetInfo::labeled(
                                                        egui::Role::Label,
                                                        true,
                                                        format!("{name} {text}"),
                                                    )
                                                });
                                                response.on_hover_text(text);
                                            });
                                        }
                                    }
                                }
                            }
                            Component::Skin { joints, .. } => {
                                let scene_objects = frame
                                    .component_scene
                                    .as_deref()
                                    .map_or(&[][..], |scene| &scene.objects);
                                component_inspector::skin_fields(ui, joints, scene_objects);
                            }
                            Component::ReflectionProbe(_)
                            | Component::LightProbe(_)
                            | Component::LightProbeVolume(_) => {}
                        }
                    });
                if added {
                    header
                        .header_response
                        .on_hover_text(Text::ComponentAddedInPlayTip.plain());
                }
                card.end(ui);
                if let (Component::AudioSource(before), Component::AudioSource(after)) =
                    (&mut before_comp.kind, &mut component.kind)
                {
                    if let Some(authored) = frame.component_scene.as_ref().and_then(|scene|
                        scene.objects.iter().find(|object| object.id == live.id)).and_then(|object| object.components.iter()
                            .find(|item| item.id == component.id)).and_then(|item| match &item.kind {
                        Component::AudioSource(source) => Some(source),
                        _ => None,
                    }) {
                        use rot_scene::component_audio::{AudioCommand, SourceAction};
                        for (changed, action) in [
                            (before.volume != after.volume, SourceAction::SetVolume(after.volume)),
                            (before.pitch != after.pitch, SourceAction::SetPitch(after.pitch)),
                            (before.looping != after.looping, SourceAction::SetLooping(after.looping)),
                        ] {
                            if changed {
                                patch.audio_values.push(AudioCommand { source_id: component.id.clone(), action });
                                patch_dirty = true;
                            }
                        }
                        for source in [before, after] {
                            source.volume = authored.volume;
                            source.pitch = authored.pitch;
                            source.looping = authored.looping;
                        }
                    }
                }
                // Play Values show the live cell. Unless it was edited, a
                // patch for another field carries the running scene's Frame.
                if let (Component::SpriteRenderer(before), Component::SpriteRenderer(after)) =
                    (&mut before_comp.kind, &mut component.kind)
                {
                    let running = frame.component_scene.as_ref().and_then(|scene| {
                        scene.objects.iter().find(|object| object.id == live.id)
                    }).and_then(|object| object.components.iter().find(|item| item.id == component.id))
                    .and_then(|item| match &item.kind {
                        Component::SpriteRenderer(sprite) => Some(sprite.frame),
                        _ => None,
                    });
                    if let Some(running) = running.filter(|_| before.frame == after.frame) {
                        before.frame = running;
                        after.frame = running;
                    }
                }
                if *component != before_comp {
                    patch.components.push((live.id.clone(), component.clone()));
                    patch_dirty = true;
                }
            });
        }
    } else if let Some(scene) = frame.component_scene.as_deref() {
        let mut selected_objects: Vec<ObjectNode> = (0..scene.objects.len())
            .filter(|&idx| selection.contains(&scene.objects[idx].id))
            .filter_map(|idx| effective_live_object(frame, idx))
            .collect();
        if selected_objects.len() == selection.len() {
            let edited_transforms = live_transform_section(ui, &mut selected_objects, state);
            for (id, xform) in edited_transforms {
                patch.transforms.insert(id, xform);
                patch_dirty = true;
            }
        } else {
            ui.label(Text::ComponentNoPlayTransform.plain());
        }
    } else {
        ui.label(Text::ComponentNoPlayTransform.plain());
    }

    if patch_dirty && !patch.is_empty() && !read_only {
        outcome.patch = Some(patch);
    }
    outcome
}

fn live_transform_section(
    ui: &mut egui::Ui,
    selected: &mut [ObjectNode],
    state: &mut LiveInspectorState,
) -> Vec<(String, Transform)> {
    ui_kit::inspector_card(ui)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            live_transform_fields(ui, selected, state)
        })
        .inner
}

fn live_transform_fields(
    ui: &mut egui::Ui,
    selected: &mut [ObjectNode],
    state: &mut LiveInspectorState,
) -> Vec<(String, Transform)> {
    let (focused, down, pressed, released, escape_pressed) = ui.input(|input| {
        (
            input.focused,
            input.pointer.button_down(egui::PointerButton::Primary),
            input.pointer.button_pressed(egui::PointerButton::Primary),
            input.pointer.button_released(egui::PointerButton::Primary),
            input.key_pressed(egui::Key::Escape),
        )
    });
    let scrub_suppressed = state.release_suppress != PointerRelease::Idle
        && state
            .release_suppress
            .suppress(ui.ctx().cumulative_frame_nr(), down, pressed, released);

    ui.strong(Text::ComponentTransform.plain());

    if let Some(scrub) = &mut state.scrub {
        for (obj, (_, xform)) in selected.iter_mut().zip(scrub.current.iter()) {
            obj.transform = xform.clone();
        }
    }

    let snapshot_before: Vec<(String, Transform)> = selected
        .iter()
        .map(|obj| (obj.id.clone(), obj.transform.clone()))
        .collect();

    let mut edit = TransformEdit::default();
    for (row_idx, (label, step, range)) in [
        (Text::ComponentPosition, 0.01, -10_000.0..=10_000.0_f32),
        (
            Text::ComponentRotation,
            1.0,
            -10_000.0_f32.to_degrees()..=10_000.0_f32.to_degrees(),
        ),
        (Text::ComponentScale, 0.01, 0.001..=1_000.0_f32),
    ]
    .into_iter()
    .enumerate()
    {
        ui_kit::vector_row(ui, label.plain(), |ui, axis, width| {
            let axis_label = [
                Text::ComponentAxisX,
                Text::ComponentAxisY,
                Text::ComponentAxisZ,
            ][axis]
                .plain();
            let scrub = ui_kit::scrub_label(ui, axis_label, ui_kit::colors(ui).axis[axis], step);
            if !scrub_suppressed && scrub.delta != 0.0 {
                for obj in selected.iter_mut() {
                    let slot = match row_idx {
                        0 => &mut obj.transform.translation[axis],
                        1 => &mut obj.transform.rotation[axis],
                        _ => &mut obj.transform.scale[axis],
                    };
                    let mut val = if row_idx == 1 {
                        slot.to_degrees()
                    } else {
                        *slot
                    };
                    let next = (f64::from(val) + scrub.delta)
                        .clamp(f64::from(*range.start()), f64::from(*range.end()));
                    if next.is_finite() {
                        val = next as f32;
                        *slot = if row_idx == 1 { val.to_radians() } else { val };
                    }
                }
            }
            let first_val = |obj: &ObjectNode| match row_idx {
                0 => obj.transform.translation[axis],
                1 => obj.transform.rotation[axis].to_degrees(),
                _ => obj.transform.scale[axis],
            };
            let first = selected.first().map(first_val).unwrap_or(0.0);
            let same = selected
                .iter()
                .all(|obj| (first_val(obj) - first).abs() < 1e-5);
            let mut display_val = first;
            let speed_mult = ui.input(|input| {
                if input.modifiers.shift {
                    10.0
                } else if input.modifiers.alt {
                    0.1
                } else {
                    1.0
                }
            });
            let current = f64::from(display_val);
            let layout = egui::Layout::centered_and_justified(ui.layout().main_dir());
            let response = ui
                .allocate_ui_with_layout(
                    egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
                    layout,
                    |ui| {
                        let id = ui.next_auto_id();
                        let ctx = ui.ctx().clone();
                        let formatter = ui.style().number_formatter.clone();
                        let field = egui::DragValue::new(&mut display_val)
                            .speed(step * speed_mult)
                            .range(range.clone())
                            .clamp_existing_to_range(false)
                            .custom_formatter(move |value, decimals| {
                                if !same && !ctx.memory(|memory| memory.has_focus(id)) {
                                    "—".into()
                                } else if ctx.memory(|memory| memory.has_focus(id)) {
                                    (value as f32).to_string()
                                } else {
                                    formatter.format(value, decimals)
                                }
                            })
                            .custom_parser(move |input| {
                                input
                                    .trim()
                                    .parse::<f64>()
                                    .ok()
                                    .or_else(|| ui_kit::eval_number(input, Some(current)))
                            });
                        ui.add(field)
                    },
                )
                .inner;
            if !scrub_suppressed
                && (response.dragged()
                    || (!same && response.changed())
                    || (same && (display_val - first).abs() > 0.0))
            {
                let applied = display_val;
                for obj in selected.iter_mut() {
                    let slot = match row_idx {
                        0 => &mut obj.transform.translation[axis],
                        1 => &mut obj.transform.rotation[axis],
                        _ => &mut obj.transform.scale[axis],
                    };
                    *slot = if row_idx == 1 {
                        applied.to_radians()
                    } else {
                        applied
                    };
                }
            }
            edit.submit |= component_inspector::enter_commits(ui, &response);
            edit.dragging |= scrub.dragging || response.dragged();
            edit.released |= scrub.released || response.drag_stopped();
        });
    }

    if scrub_suppressed {
        return Vec::new();
    }
    if state.scrub.is_some() && (escape_pressed || !focused) {
        let originals = state.scrub.take().expect("checked scrub").originals;
        state.release_suppress = PointerRelease::Pending;
        if escape_pressed {
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        ui.ctx().request_repaint();
        return originals;
    }
    if edit.dragging {
        let scrub = state.scrub.get_or_insert_with(|| LiveTransformScrub {
            originals: snapshot_before.clone(),
            current: snapshot_before.clone(),
        });
        scrub.current = selected
            .iter()
            .map(|obj| (obj.id.clone(), obj.transform.clone()))
            .collect();
        ui.ctx().request_repaint();
    } else if edit.released {
        state.scrub = None;
        ui.ctx().request_repaint();
    } else if state.scrub.is_some() {
        state.scrub = None;
    }

    selected
        .iter()
        .zip(snapshot_before.iter())
        .filter(|(obj, (_, prev))| obj.transform != *prev)
        .filter(|(obj, _)| obj.transform.validate().is_ok())
        .map(|(obj, _)| (obj.id.clone(), obj.transform.clone()))
        .collect()
}

fn edit_live_script_property(
    ui: &mut egui::Ui,
    comp_id: &str,
    name: &str,
    value: &mut PropertyValue,
    text_draft: &mut Option<(String, String, String)>,
) {
    match value {
        PropertyValue::Number(num) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                let mut val = *num;
                let response = ui
                    .add(egui::DragValue::new(&mut val).speed(0.05))
                    .labelled_by(label);
                if (response.dragged()
                    || component_inspector::enter_commits(ui, &response)
                    || response.changed())
                    && val.is_finite()
                {
                    *num = val;
                }
            });
        }
        PropertyValue::Bool(flag) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                ui.checkbox(flag, "").labelled_by(label);
            });
        }
        PropertyValue::Text(text) => {
            ui_kit::property_row_with_label(ui, name, |ui, label| {
                let is_active = text_draft
                    .as_ref()
                    .is_some_and(|(cid, pname, _)| cid == comp_id && pname == name);
                let escape = is_active && ui.input(|i| i.key_pressed(egui::Key::Escape));
                let mut buf = if is_active {
                    text_draft
                        .as_ref()
                        .map(|(_, _, draft)| draft.clone())
                        .unwrap_or_default()
                } else {
                    text.clone()
                };
                let response = ui
                    .add(
                        egui::TextEdit::singleline(&mut buf)
                            .desired_width(ui.available_width())
                            .char_limit(rot_scene::MAX_PROPERTY_TEXT_BYTES),
                    )
                    .labelled_by(label);
                if escape {
                    *text_draft = None;
                    response.surrender_focus();
                } else if component_inspector::enter_commits(ui, &response) || response.lost_focus()
                {
                    if is_active {
                        *text = buf;
                    }
                    *text_draft = None;
                } else if response.has_focus() || response.changed() {
                    *text_draft = Some((comp_id.to_owned(), name.to_owned(), buf));
                }
            });
        }
        PropertyValue::Vec3(vec) => {
            ui_kit::vector_row(ui, name, |ui, axis, width| {
                let mut v = vec[axis];
                let response = ui
                    .allocate_ui_with_layout(
                        egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
                        egui::Layout::centered_and_justified(ui.layout().main_dir()),
                        |ui| ui.add(egui::DragValue::new(&mut v).speed(0.05)),
                    )
                    .inner;
                if (response.dragged()
                    || component_inspector::enter_commits(ui, &response)
                    || response.changed())
                    && v.is_finite()
                {
                    vec[axis] = v;
                }
            });
        }
        _ => {}
    }
}
