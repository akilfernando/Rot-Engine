//! Component property controls. The scene session owns committed values.
use super::component_workspace::{component_audio, component_game_ui, component_particles};
use super::{component_field, component_light_probe, component_menu, component_reflection_probe};
use crate::strings::Text;
use crate::ui_kit;
use crate::workspace::Action;
use eframe::egui;
use rot_scene::component_scene::{
    AnimatorStart, CameraClip, CameraView, Component, ComponentInstance, Geometry, JointKind,
    ObjectNode, OrthographicClip, RigidBodyType, ScriptMovement, ScriptSourceKind, TransformLens,
    TransformOrthographic,
};
use rot_scene::{
    AnimatorCondition, AnimatorParam, AnimatorState, AnimatorStateMachine, AnimatorTransition,
    BehaviorBinding, BindingTarget, ColliderRole, ColliderShape, Light, LightKind, LocalShadow,
    OpaqueMaterial, Primitive, ShadowQuality, SunShadow, MAX_ANIMATOR_NAME_LEN,
    MAX_ANIMATOR_PARAMS, MAX_ANIMATOR_STATES, MAX_ANIMATOR_TRANSITIONS, MAX_TRANSITION_CONDITIONS,
    MAX_TRANSITION_DURATION_SECS,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::RangeInclusive,
};

pub(super) enum AddComponent {
    AudioSource,
    AudioListener,
    KeepAcrossScenes,
    ParticleSystem,
    SpriteRenderer,
    Tilemap,
    Water,
    Decal,
    LineRenderer,
    TrailRenderer,
    TwoBoneIk,
    Vehicle,
    UiCanvas,
    UiRect,
    UiText,
    UiImage,
    UiButton,
    UiSlider,
    UiToggle,
    UiInputField,
    UiLayout,
    UiDropdown,
    NavAgent,
    NavLink,
    NavArea,
    NavObstacle,
    AiController,
    BehaviorTree,
    NetSync,
    Timeline,
    MeshRenderer,
    Foliage,
    Collider,
    RigidBody,
    Joint,
    CharacterController,
    Camera,
    Light,
    DirectionalLight,
    SpotLight,
    ReflectionProbe,
    LightProbe,
    Script { source: String, owner: String },
    AudioReverbZone,
    PostProcessVolume,
    AnimationPlayer,
}

impl AddComponent {
    pub(super) fn label(&self) -> Text {
        match self {
            Self::AudioSource => Text::AudioSource,
            Self::AudioListener => Text::AudioListener,
            Self::KeepAcrossScenes => Text::KeepAcrossScenes,
            Self::AudioReverbZone => Text::AudioReverbZone,
            Self::PostProcessVolume => Text::PostVolume,
            Self::AnimationPlayer => Text::AnimationPlayer,
            Self::ParticleSystem => Text::ParticleSystem,
            Self::SpriteRenderer => Text::SpriteRenderer,
            Self::Tilemap => Text::Tilemap,
            Self::Water => Text::Water,
            Self::Decal => Text::Decal,
            Self::LineRenderer => Text::LineRenderer,
            Self::TrailRenderer => Text::TrailRenderer,
            Self::TwoBoneIk => Text::TwoBoneIk,
            Self::Vehicle => Text::Vehicle,
            Self::UiCanvas => Text::UiCanvas,
            Self::UiRect => Text::UiRect,
            Self::UiText => Text::UiCaption,
            Self::UiImage => Text::UiImage,
            Self::UiButton => Text::UiButton,
            Self::UiSlider => Text::UiSlider,
            Self::UiToggle => Text::UiToggle,
            Self::UiInputField => Text::UiInputField,
            Self::UiLayout => Text::UiLayout,
            Self::UiDropdown => Text::UiDropdown,
            Self::NavAgent => Text::NavAgent,
            Self::NavLink => Text::NavLink,
            Self::NavArea => Text::NavArea,
            Self::NavObstacle => Text::NavObstacle,
            Self::AiController => Text::AiController,
            Self::BehaviorTree => Text::BehaviorTree,
            Self::NetSync => Text::NetSync,
            Self::Timeline => Text::Timeline,
            Self::MeshRenderer => Text::ComponentMeshRenderer,
            Self::Foliage => Text::ComponentFoliage,
            Self::Collider => Text::ComponentCollider,
            Self::RigidBody => Text::ComponentRigidBody,
            Self::Joint => Text::ComponentJoint,
            Self::CharacterController => Text::ComponentCharacterController,
            Self::Camera => Text::ComponentCamera,
            Self::Light => Text::ComponentLight,
            Self::DirectionalLight => Text::LabelCreateDirectionalLight,
            Self::SpotLight => Text::LabelCreateSpotLight,
            Self::ReflectionProbe => Text::ReflectionProbe,
            Self::LightProbe => Text::LightProbe,
            Self::Script { .. } => Text::ComponentScript,
        }
    }

    pub(super) fn instance(self, id: String) -> ComponentInstance {
        ComponentInstance {
            id,
            enabled: true,
            kind: match self {
                Self::AudioSource => Component::AudioSource(Default::default()),
                Self::AudioListener => Component::AudioListener,
                Self::KeepAcrossScenes => Component::KeepAcrossScenes,
                Self::AudioReverbZone => Component::AudioReverbZone(Default::default()),
                Self::PostProcessVolume => Component::PostProcessVolume(Default::default()),
                Self::AnimationPlayer => Component::AnimationPlayer(Default::default()),
                Self::ParticleSystem => Component::ParticleSystem(Default::default()),
                Self::SpriteRenderer => Component::SpriteRenderer(Default::default()),
                Self::Tilemap => Component::Tilemap(Default::default()),
                // Added by hand, water floats bodies and has a foam line;
                // data that leaves Buoyancy or Foam out keeps 0.
                Self::Water => Component::Water(rot_scene::water::Water {
                    buoyancy: 1.0,
                    foam: 0.15,
                    ..Default::default()
                }),
                Self::Decal => Component::Decal(Default::default()),
                Self::LineRenderer => Component::LineRenderer(Default::default()),
                Self::TrailRenderer => Component::TrailRenderer(Default::default()),
                Self::TwoBoneIk => Component::TwoBoneIk(Default::default()),
                Self::Vehicle => Component::Vehicle(Default::default()),
                Self::UiCanvas => Component::UiCanvas(Default::default()),
                Self::UiRect => Component::UiRect(Default::default()),
                Self::UiText => Component::UiText(Default::default()),
                Self::UiImage => Component::UiImage(Default::default()),
                Self::UiButton => Component::UiButton(Default::default()),
                Self::UiSlider => Component::UiSlider(Default::default()),
                Self::UiToggle => Component::UiToggle(Default::default()),
                Self::UiInputField => Component::UiInputField(Default::default()),
                Self::UiLayout => Component::UiLayout(Default::default()),
                Self::UiDropdown => Component::UiDropdown(Default::default()),
                Self::NavAgent => Component::NavAgent(Default::default()),
                Self::NavLink => Component::NavLink(Default::default()),
                Self::NavArea => Component::NavArea(Default::default()),
                Self::NavObstacle => Component::NavObstacle(Default::default()),
                Self::AiController => Component::AiController(Default::default()),
                Self::BehaviorTree => Component::BehaviorTree(Default::default()),
                Self::NetSync => Component::NetSync(Default::default()),
                Self::Timeline => Component::Timeline(Default::default()),
                Self::ReflectionProbe => Component::ReflectionProbe(Default::default()),
                Self::LightProbe => Component::LightProbe(Default::default()),
                Self::Foliage => Component::Foliage(Default::default()),
                Self::MeshRenderer => Component::MeshRenderer {
                    geometry: Geometry::Cube,
                    tint: [1.0; 4],
                    material: None,
                    lod_levels: Vec::new(),
                    cast_shadows: Default::default(),
                    is_static: false,
                },
                Self::Collider => Component::Collider {
                    role: ColliderRole::Blocker,
                    offset: [0.0; 3],
                    shape: ColliderShape::default(),
                    friction: rot_scene::DEFAULT_COLLIDER_FRICTION,
                    bounciness: 0.0,
                    one_way: None,
                },
                Self::RigidBody => Component::RigidBody {
                    body_type: RigidBodyType::Dynamic,
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.05,
                    gravity_scale: 1.0,
                    lock_translation: [false; 3],
                    lock_rotation: [false; 3],
                    ccd: false,
                },
                Self::Joint => Component::Joint {
                    kind: JointKind::Fixed,
                    connected_body: None,
                    anchor: [0.0; 3],
                    connected_anchor: [0.0; 3],
                    axis: [0.0, 1.0, 0.0],
                    limits: None,
                    rest_length: 1.0,
                    stiffness: 10.0,
                    damping: 1.0,
                    collide_connected: false,
                    motor: None,
                },
                Self::CharacterController => Component::CharacterController {
                    radius: 0.4,
                    height: 1.8,
                    offset: [0.0, 0.0, 0.0],
                    slope_limit_degrees: 45.0,
                    step_height: 0.35,
                    skin_width: 0.02,
                    snap_to_ground: 0.2,
                },
                Self::Camera => Component::Camera {
                    priority: 0,
                    output: None,
                    view: CameraView::transform_perspective(45.0),
                    post_processing: Default::default(),
                },
                Self::Script { source, owner } => Component::Script {
                    binding: BehaviorBinding {
                        target: BindingTarget::Object(owner),
                        source_id: source,
                        enabled: true,
                        properties: BTreeMap::new(),
                        state_defaults: BTreeMap::new(),
                        commands: BTreeMap::new(),
                    },
                    source_kind: Some(ScriptSourceKind::Asset),
                    movement: ScriptMovement::Ordinary,
                },
                Self::Light | Self::DirectionalLight | Self::SpotLight => {
                    let light = match self {
                        Self::DirectionalLight => Light::directional(None),
                        Self::SpotLight => Light::spot(None),
                        _ => Light::point(None),
                    };
                    Component::Light {
                        color: light.color,
                        intensity: light.intensity,
                        kind: light.kind,
                    }
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct TransformEdit {
    pub submit: bool,
    pub dragging: bool,
    pub released: bool,
}

impl TransformEdit {
    pub(super) fn merge(&mut self, other: Self) {
        self.submit |= other.submit;
        self.dragging |= other.dragging;
        self.released |= other.released;
    }
}

pub(super) fn transform(ui: &mut egui::Ui, draft: &mut ObjectNode) -> TransformEdit {
    let _object = component_field::draft_object(ui, &draft.id, &draft.name);
    let _card = component_field::draft_component(ui, Text::ComponentTransform.plain());
    ui.strong(Text::ComponentTransform.plain());
    let transform = &mut draft.transform;
    let mut edit = transform_vector(
        ui,
        Text::ComponentPosition,
        &mut transform.translation,
        0.01,
        -10_000.0..=10_000.0,
    );
    let mut degrees = transform.rotation.map(f32::to_degrees);
    let before = degrees;
    let max_rotation = 10_000.0_f32.to_degrees();
    edit.merge(transform_vector(
        ui,
        Text::ComponentRotation,
        &mut degrees,
        1.0,
        -max_rotation..=max_rotation,
    ));
    for (index, value) in degrees.into_iter().enumerate() {
        if value != before[index] {
            transform.rotation[index] = value.to_radians().clamp(-10_000.0, 10_000.0);
        }
    }
    edit.merge(transform_vector(
        ui,
        Text::ComponentScale,
        &mut transform.scale,
        0.01,
        0.001..=1_000.0,
    ));
    edit
}

pub(super) fn enter_commits(ui: &egui::Ui, response: &egui::Response) -> bool {
    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

fn transform_vector(
    ui: &mut egui::Ui,
    label: Text,
    values: &mut [f32; 3],
    step: f64,
    range: std::ops::RangeInclusive<f32>,
) -> TransformEdit {
    let mut edit = TransformEdit::default();
    ui_kit::vector_row(ui, label.plain(), |ui, axis, width| {
        let axis_label = [
            Text::ComponentAxisX,
            Text::ComponentAxisY,
            Text::ComponentAxisZ,
        ][axis]
            .plain();
        let scrub = ui_kit::scrub_label(ui, axis_label, ui_kit::colors(ui).axis[axis], step);
        if scrub.delta != 0.0 {
            let next = (f64::from(values[axis]) + scrub.delta)
                .clamp(f64::from(*range.start()), f64::from(*range.end()));
            if next.is_finite() {
                values[axis] = next as f32;
            }
        }
        let speed_mult = ui.input(|input| {
            if input.modifiers.shift {
                10.0
            } else if input.modifiers.alt {
                0.1
            } else {
                1.0
            }
        });
        let original = values[axis];
        let typed_invalid = std::cell::Cell::new(None);
        let layout = egui::Layout::centered_and_justified(ui.layout().main_dir());
        let response = ui
            .allocate_ui_with_layout(
                egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
                layout,
                |ui| {
                    ui.add(
                        component_field::drag_value(
                            ui,
                            &mut values[axis],
                            &typed_invalid,
                            range.clone(),
                        )
                        .speed(step * speed_mult),
                    )
                },
            )
            .inner;
        component_field::remember_input(&response);
        let drag_end = scrub.released || response.drag_stopped();
        if drag_end || (values[axis] != original && !response.dragged()) {
            component_field::note(ui, label);
        }
        let escape =
            response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Escape));
        if escape {
            component_field::cancel(ui, response.id);
        }
        component_field::number_feedback(
            ui,
            &response,
            if escape {
                Some(false)
            } else {
                typed_invalid.get()
            },
        );
        edit.submit |= response.changed() && !response.dragged();
        edit.dragging |= scrub.dragging || response.dragged();
        edit.released |= scrub.released || response.drag_stopped();
    });
    edit
}

pub(in crate::scene_editor) fn vector(
    ui: &mut egui::Ui,
    label: Text,
    values: &mut [f32; 3],
    speed: f64,
    range: RangeInclusive<f32>,
) -> TransformEdit {
    let before = *values;
    ui_kit::vector_row(ui, label.plain(), |ui, axis, width| {
        let preview =
            component_field::scrub_axis(ui, label, axis, &mut values[axis], speed, &range);
        ui.allocate_ui_with_layout(
            egui::vec2(width, ui_kit::tokens::CONTROL_HEIGHT),
            egui::Layout::centered_and_justified(ui.layout().main_dir()),
            |ui| {
                if let Some(preview) = preview {
                    ui.label(preview.to_string());
                } else {
                    component_field::number(ui, &mut values[axis], label, speed, range.clone());
                }
            },
        );
    });
    TransformEdit {
        submit: before != *values,
        ..Default::default()
    }
}

pub(super) fn component_label(component: &Component) -> Text {
    match component {
        Component::AudioSource(_) => Text::AudioSource,
        Component::AudioListener => Text::AudioListener,
        Component::KeepAcrossScenes => Text::KeepAcrossScenes,
        Component::AudioReverbZone(_) => Text::AudioReverbZone,
        Component::PostProcessVolume(_) => Text::PostVolume,
        Component::AnimationPlayer(_) => Text::AnimationPlayer,
        Component::ParticleSystem(_) => Text::ParticleSystem,
        Component::SpriteRenderer(_) => Text::SpriteRenderer,
        Component::Tilemap(_) => Text::Tilemap,
        Component::Water(_) => Text::Water,
        Component::Decal(_) => Text::Decal,
        Component::LineRenderer(_) => Text::LineRenderer,
        Component::TrailRenderer(_) => Text::TrailRenderer,
        Component::TwoBoneIk(_) => Text::TwoBoneIk,
        Component::Vehicle(_) => Text::Vehicle,
        Component::UiCanvas(_) => Text::UiCanvas,
        Component::UiRect(_) => Text::UiRect,
        Component::UiText(_) => Text::UiCaption,
        Component::UiImage(_) => Text::UiImage,
        Component::UiButton(_) => Text::UiButton,
        Component::UiSlider(_) => Text::UiSlider,
        Component::UiToggle(_) => Text::UiToggle,
        Component::UiInputField(_) => Text::UiInputField,
        Component::UiLayout(_) => Text::UiLayout,
        Component::UiDropdown(_) => Text::UiDropdown,
        Component::NavAgent(_) => Text::NavAgent,
        Component::NavLink(_) => Text::NavLink,
        Component::NavArea(_) => Text::NavArea,
        Component::NavObstacle(_) => Text::NavObstacle,
        Component::AiController(_) => Text::AiController,
        Component::BehaviorTree(_) => Text::BehaviorTree,
        Component::NetSync(_) => Text::NetSync,
        Component::Timeline(_) => Text::Timeline,
        Component::Camera { .. } => Text::ComponentCamera,
        Component::Animator { .. } => Text::ComponentAnimator,
        Component::ReflectionProbe(_) => Text::ReflectionProbe,
        Component::LightProbe(_) => Text::LightProbe,
        Component::Script { .. } => Text::ComponentScript,
        Component::MeshRenderer { .. } => Text::ComponentMeshRenderer,
        Component::Foliage(_) => Text::ComponentFoliage,
        Component::Light {
            kind: LightKind::Point { .. },
            ..
        } => Text::LabelCreateLight,
        Component::Light {
            kind: LightKind::Spot { .. },
            ..
        } => Text::LabelCreateSpotLight,
        Component::Light { .. } => Text::LabelCreateDirectionalLight,
        Component::Collider { .. } => Text::ComponentCollider,
        Component::RigidBody { .. } => Text::ComponentRigidBody,
        Component::Joint { .. } => Text::ComponentJoint,
        Component::CharacterController { .. } => Text::ComponentCharacterController,
        Component::Skin { .. } => Text::ComponentSkin,
    }
}

pub(super) fn mesh_renderer_heading(ordinal: Option<usize>) -> std::borrow::Cow<'static, str> {
    let label = Text::ComponentMeshRenderer.plain();
    ordinal.map_or_else(|| label.into(), |index| format!("{label} {index}").into())
}

use super::component_workspace::component_animation_preview::{self, PreviewControls, PreviewEdit};

#[path = "component_collider_inspector.rs"]
mod collider_inspector;
use collider_inspector::{attached_body_type, collider_fields, collider_warning};
pub(super) use collider_inspector::{collider_material_fields, ColliderKind};

use super::component_workspace::asset_panel::Browser;
use super::component_workspace::component_declared_properties::{
    self, Metadata, References, Reveal,
};

pub(super) struct ComponentControls<'a> {
    pub property_metadata: &'a BTreeMap<String, Metadata>,
    pub references: &'a References<'a>,
    pub actions: &'a rot_scene::input::ActionMap,
    pub scene_objects: &'a [ObjectNode],
    pub driven_by_layout: bool,
    pub link_bindings: &'a [rot_behavior::nav_preview::NavLinkBinding],
    pub asset_browser: &'a Browser,
    pub reveal: Option<&'a str>,
    pub(super) animation_preview: Option<PreviewControls<'a>>,
    pub(super) allow_animation_preview: bool,
    pub(super) allow_new_material: bool,
    pub(super) allow_light_aim: bool,
    pub(super) allow_sound_cues: bool,
    pub(super) sound_audition:
        &'a mut super::component_workspace::component_sound_audition::SoundAudition,
    pub(super) allow_script_properties: bool,
    pub(super) diagnostic: Option<&'a rot_behavior::Diagnostic>,
    pub(super) allow_collider_fit: bool,
    pub(super) allow_mesh_reveal: bool,
    pub(super) collider_fit_feedback: Option<(&'a str, Text)>,
    pub(super) clipboard: Option<&'a ComponentInstance>,
    pub(super) collider_edit: &'a super::component_workspace::component_collider::InspectorState,
    pub(super) legacy_display: bool,
    pub(super) sorting_layers: &'a rot_scene::sorting_layers::SortingLayers,
    pub(super) probe: component_reflection_probe::Controls,
    pub(super) editor_script_buttons: EditorScriptButtons<'a>,
    /// Animation Clip files in Assets by asset ID.
    pub(super) animation_clips: &'a BTreeMap<String, rot_assets::AnimationClipFile>,
    /// Timeline files in Assets by asset ID, and their readable content.
    pub(super) timeline_files: &'a BTreeMap<String, rot_assets::TimelineFile>,
    pub(super) timeline_sequences:
        &'a BTreeMap<String, rot_scene::timeline_sequence::TimelineSequence>,
}
use super::component_workspace::editor_scripts::buttons::{
    self as editor_script_buttons, Buttons as EditorScriptButtons, Click as EditorScriptClick,
};

pub(super) struct ComponentEdits {
    pub(super) editor_script: Option<EditorScriptClick>,
    pub(super) submit: bool,
    pub(super) menu: Option<(usize, component_menu::Action)>,
    pub(super) material: Option<super::component_workspace::component_material::Request>,
    pub(super) animation_preview: Option<PreviewEdit>,
    pub(super) animator_revision: Option<(String, u64)>,
    pub(super) collider: Option<String>,
    pub(super) collider_fit: Option<String>,
    pub(super) mesh_reveal: Option<String>,
    pub(super) light_aim: Option<String>,
    pub(super) script_reveal: Option<Reveal>,
    pub(super) script_property: Option<super::component_workspace::component_property::Request>,
    pub(super) manual_property_menu_focus: Option<egui::Id>,
    pub(super) sound_cue: Option<super::component_workspace::component_sound::Request>,
    pub(super) sensor_binding: Option<super::component_workspace::component_sensor::Request>,
    pub(super) reflection_probe: Option<(String, component_reflection_probe::Edit)>,
    pub(super) light_probe: Option<(String, component_reflection_probe::Edit)>,
    /// A clip key edited on an Animation Player card.
    pub(super) animation_clip:
        Option<super::component_workspace::component_animation_player::ClipEdit>,
}

pub(super) fn components(
    ui: &mut egui::Ui,
    draft: &mut ObjectNode,
    meshes: &rot_app::MeshMap,
    assets: Option<&rot_assets::AssetStore>,
    materials: &BTreeMap<String, OpaqueMaterial>,
    material_files: &BTreeMap<String, rot_assets::MaterialFile>,
    controls: ComponentControls<'_>,
) -> ComponentEdits {
    let ComponentControls {
        property_metadata,
        references,
        actions,
        scene_objects,
        driven_by_layout,
        asset_browser,
        allow_new_material,
        allow_light_aim,
        allow_sound_cues,
        sound_audition,
        allow_script_properties,
        diagnostic,
        collider_edit,
        allow_collider_fit,
        allow_mesh_reveal,
        collider_fit_feedback,
        link_bindings,
        animation_preview,
        allow_animation_preview,
        reveal,
        clipboard,
        legacy_display,
        sorting_layers,
        probe,
        editor_script_buttons: script_buttons,
        animation_clips,
        timeline_files,
        timeline_sequences,
    } = controls;
    use super::component_workspace::component_material::{Intent, Request};
    use super::component_workspace::component_sound::Request as SoundCueRequest;
    let mut editor_script = None;
    let mut sound_cue = None;
    let mut script_property = None;
    let mut manual_property_menu_focus = None;
    let mut script_reveal = None;
    let mut sensor_binding = None;
    let mut material_request = None;
    let mut collider_request = None;
    let mut fit_request = None;
    let mut mesh_reveal = None;
    let mut light_aim = None;
    let mut animator_revision = None;
    let mut preview_edit = None;
    let mut reflection_probe = None;
    let mut light_probe = None;
    let mut animation_clip = None;
    let mut submit = false;
    let mut menu = None;
    let count = draft.components.len();
    let multiple_renderers = draft
        .components
        .iter()
        .filter(|component| matches!(component.kind, Component::MeshRenderer { .. }))
        .take(2)
        .count()
        == 2;
    let has_mesh_renderer = draft.collider_geometry().is_some();
    let has_active_skin = draft
        .components
        .iter()
        .any(|component| component.enabled && matches!(component.kind, Component::Skin { .. }));
    let collider_body_type = attached_body_type(draft, scene_objects);
    let mut renderer_count = 0;
    let draft_id = draft.id.clone();
    let _draft_scope = component_field::draft_object(ui, &draft.id, &draft.name);
    for (index, component) in draft.components.iter_mut().enumerate() {
        let label = component_label(&component.kind);
        let heading =
            if multiple_renderers && matches!(component.kind, Component::MeshRenderer { .. }) {
                renderer_count += 1;
                mesh_renderer_heading(Some(renderer_count))
            } else {
                label.plain().into()
            };
        let editable = matches!(
            component.kind,
            Component::MeshRenderer { .. }
                | Component::Foliage(_)
                | Component::Collider { .. }
                | Component::RigidBody { .. }
                | Component::Joint { .. }
                | Component::CharacterController { .. }
                | Component::Camera { .. }
                | Component::Light { .. }
                | Component::ReflectionProbe(_)
                | Component::LightProbe(_)
                | Component::Animator { .. }
                | Component::Skin { .. }
                | Component::AudioSource(_)
                | Component::AudioListener
                | Component::KeepAcrossScenes
                | Component::AudioReverbZone(_)
                | Component::PostProcessVolume(_)
                | Component::AnimationPlayer(_)
                | Component::ParticleSystem(_)
                | Component::SpriteRenderer(_)
                | Component::Tilemap(_)
                | Component::Water(_)
                | Component::Decal(_)
                | Component::LineRenderer(_)
                | Component::TrailRenderer(_)
                | Component::TwoBoneIk(_)
                | Component::Vehicle(_)
                | Component::UiCanvas(_)
                | Component::UiRect(_)
                | Component::UiText(_)
                | Component::UiImage(_)
                | Component::UiButton(_)
                | Component::UiSlider(_)
                | Component::UiToggle(_)
                | Component::UiInputField(_)
                | Component::NavAgent(_)
                | Component::NavLink(_)
                | Component::NavArea(_)
                | Component::NavObstacle(_)
                | Component::AiController(_)
                | Component::BehaviorTree(_)
                | Component::NetSync(_)
                | Component::Timeline(_)
                | Component::UiLayout(_)
                | Component::UiDropdown(_)
                | Component::Script {
                    source_kind: Some(_),
                    ..
                }
        );
        let id = ui.make_persistent_id((&draft.id, &component.id));
        let mut card = ui_kit::inspector_card(ui).begin(ui);
        let can_paste =
            clipboard.is_some_and(|entry| component_menu::matches(&entry.kind, &component.kind));
        let mut header = egui::collapsing_header::CollapsingState::load_with_default_open(
            ui.ctx(),
            id,
            editable,
        )
        .show_header(&mut card.content_ui, |ui| {
            let title = ui.add(
                egui::Label::new(egui::RichText::new(heading.as_ref()).strong())
                    .sense(egui::Sense::click()),
            );
            // A wide field elsewhere in the scroll area can expand its content
            // width. Keep the header actions inside the visible Inspector.
            let mut actions = ui.available_rect_before_wrap();
            actions.max.x = actions.max.x.min(ui.clip_rect().right()).max(actions.min.x);
            let actions = egui::UiBuilder::new()
                .max_rect(actions)
                .layout(egui::Layout::right_to_left(egui::Align::Center));
            ui.scope_builder(actions, |ui| {
                if let Some(action) =
                    component_menu::show(ui, can_paste, index > 0, index + 1 < count)
                {
                    menu = Some((index, action));
                }
                let enabled = ui
                    .checkbox(&mut component.enabled, "")
                    .on_hover_text(Text::ComponentEnabled.plain());
                #[cfg(test)]
                component_field::remember_test_field(ui, Text::ComponentEnabled, enabled.id);
                if enabled.changed() {
                    component_field::note(ui, Text::ComponentEnabled);
                }
                enabled.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::Role::CheckBox,
                        enabled.enabled(),
                        component.enabled,
                        format!("{} {heading}", Text::ComponentEnable.plain()),
                    )
                });
            });
            title.context_menu(|ui| {
                if let Some(chosen) =
                    component_menu::items(ui, can_paste, index > 0, index + 1 < count)
                {
                    menu = Some((index, chosen));
                }
            });
            title
        });
        if reveal == Some(component.id.as_str()) {
            header.set_open(true);
        }
        let card_scope = component_field::draft_component(ui, &heading);
        let (_, title, _) = header.body_unindented(|ui| match &mut component.kind {
            Component::Foliage(foliage) => {
                mesh_reveal = mesh_fields(
                    ui,
                    &mut foliage.geometry,
                    &mut foliage.material,
                    meshes,
                    assets,
                    asset_browser,
                    materials,
                    material_files,
                    allow_mesh_reveal,
                )
                .or(mesh_reveal.take());
                ui_kit::property_row(ui, Text::FoliagePlacementCount.plain(), |ui| {
                    ui.label(foliage.placements.len().to_string());
                });
                super::component_workspace::component_foliage_settings::fields(ui, foliage);
            }
            Component::MeshRenderer {
                geometry,
                tint,
                material,
                lod_levels,
                cast_shadows,
                is_static,
            } => {
                if let Some(id) = mesh_fields(
                    ui,
                    geometry,
                    material,
                    meshes,
                    assets,
                    asset_browser,
                    materials,
                    material_files,
                    allow_mesh_reveal,
                ) {
                    mesh_reveal = Some(id);
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            allow_new_material,
                            egui::Button::new(Text::MaterialNew.plain()),
                        )
                        .on_disabled_hover_text(Text::ComponentPrefabMaterialSource.plain())
                        .clicked()
                    {
                        material_request = Some(Request {
                            component: component.id.clone(),
                            intent: Intent::Create,
                        });
                    }
                    if ui
                        .add_enabled(
                            material.is_some(),
                            egui::Button::new(Text::MaterialEdit.plain()),
                        )
                        .clicked()
                    {
                        material_request = material.clone().map(|id| Request {
                            component: component.id.clone(),
                            intent: Intent::Edit(id),
                        });
                    }
                    if ui
                        .add_enabled(
                            material.is_some(),
                            egui::Button::new(Text::MaterialMakeUnique.plain()),
                        )
                        .on_disabled_hover_text(Text::MaterialAssignBeforeCopy.plain())
                        .clicked()
                    {
                        material_request = material.clone().map(|id| Request {
                            component: component.id.clone(),
                            intent: Intent::MakeUnique(id),
                        });
                    }
                });
                ui_kit::property_row_with_label(ui, Text::ComponentTint.plain(), |ui, label| {
                    let mut color = *tint;
                    if ui
                        .color_edit_button_rgba_unmultiplied(&mut color)
                        .labelled_by(label)
                        .changed()
                    {
                        *tint = color;
                    }
                });
                super::component_shadows::cast_shadows_field(ui, cast_shadows);
                super::component_shadows::static_field(ui, is_static);
                super::component_lod::fields(
                    ui,
                    geometry,
                    lod_levels,
                    meshes,
                    assets,
                    asset_browser,
                    has_active_skin,
                );
            }
            Component::Collider {
                role,
                offset,
                shape,
                friction,
                bounciness,
                one_way,
            } => {
                if matches!(
                    shape,
                    ColliderShape::Box { .. } | ColliderShape::Sphere { .. }
                ) {
                    if let Some((_, reason)) = collider_edit
                        .entries
                        .iter()
                        .find(|(id, _)| id == &component.id)
                    {
                        let active = collider_edit.active.as_ref() == Some(&component.id);
                        let response = ui.add_enabled(
                            reason.is_none(),
                            egui::Button::selectable(active, Text::EditCollider.plain()),
                        );
                        let response = if let Some(reason) = reason {
                            response.on_disabled_hover_text(reason.plain())
                        } else {
                            let hint = if matches!(shape, ColliderShape::Sphere { .. }) {
                                Text::ColliderRadiusEditHint
                            } else {
                                Text::ColliderEditHint
                            };
                            response.on_hover_text(hint.plain())
                        };
                        if response.clicked() {
                            collider_request = Some(component.id.clone());
                        }
                    }
                }
                let fit_hint = match shape {
                    ColliderShape::Box { .. } => Some(Text::BoxFitHint),
                    ColliderShape::Sphere { .. } => Some(Text::SphereFitHint),
                    ColliderShape::Capsule { .. } => Some(Text::CapsuleFitHint),
                    ColliderShape::Mesh { .. } => None,
                };
                if let Some(hint) = fit_hint {
                    if ui
                        .add_enabled(
                            allow_collider_fit,
                            egui::Button::new(Text::BoxFitToMesh.plain()),
                        )
                        .on_hover_text(hint.plain())
                        .on_disabled_hover_text(Text::ColliderFinishEdit.plain())
                        .clicked()
                    {
                        fit_request = Some(component.id.clone());
                    }
                }
                if let Some((id, hint)) = collider_fit_feedback {
                    if id == component.id.as_str() {
                        ui.weak(hint.plain());
                    }
                }
                submit |= collider_fields(ui, role, offset, shape, friction, bounciness, one_way);
                if let ColliderShape::Mesh { convex } = shape {
                    if !has_mesh_renderer {
                        collider_warning(ui, Text::MeshColliderNeedsRenderer);
                    }
                    if !*convex && collider_body_type == Some(RigidBodyType::Dynamic) {
                        collider_warning(ui, Text::MeshColliderDynamic);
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
            } => {
                submit |= rigid_body_fields(
                    ui,
                    body_type,
                    mass,
                    linear_damping,
                    angular_damping,
                    gravity_scale,
                    lock_translation,
                    lock_rotation,
                    ccd,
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
            } => {
                submit |= joint_fields(
                    ui,
                    &draft_id,
                    &component.id,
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
                submit |= character_controller_fields(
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
            Component::Light {
                color,
                intensity,
                kind,
            } => {
                submit |= light_fields(ui, color, intensity, kind);
                if matches!(kind, LightKind::Spot { .. } | LightKind::Directional { .. })
                    && ui
                        .add_enabled(allow_light_aim, egui::Button::new(Text::SpotAim.plain()))
                        .on_hover_text(Text::SpotAimOwnerEffect.plain())
                        .clicked()
                {
                    light_aim = Some(component.id.clone());
                }
            }
            Component::Camera {
                view,
                priority,
                output,
                post_processing,
            } => {
                submit |= camera_priority_field(ui, priority);
                let (changed, reveal) = super::component_workspace::component_camera::output_fields(
                    ui,
                    &component.id,
                    output,
                    references,
                );
                submit |= changed;
                if reveal.is_some() {
                    script_reveal = reveal;
                }
                submit |= super::component_chase_camera::view_fields(ui, view, references, actions);
                super::component_workspace::component_post_volume::camera_fields(
                    ui,
                    post_processing,
                    output.as_ref(),
                );
            }
            Component::ReflectionProbe(value) => {
                let (changed, edit) = component_reflection_probe::fields(
                    ui,
                    &component.id,
                    value,
                    component.enabled,
                    assets,
                    &probe,
                );
                submit |= changed;
                if let Some(edit) = edit {
                    reflection_probe = Some((component.id.clone(), edit));
                }
            }
            Component::LightProbe(value) => {
                let (changed, edit) = component_light_probe::fields(
                    ui,
                    &component.id,
                    value,
                    component.enabled,
                    &probe,
                );
                submit |= changed;
                if let Some(edit) = edit {
                    light_probe = Some((component.id.clone(), edit));
                }
            }
            Component::Animator {
                binding,
                start_playback,
                playback_speed,
                state_machine,
                root_motion,
            } => {
                animator_start_fields(ui, start_playback, actions);
                if let Some(revision) = animator_fields(ui, binding, assets) {
                    animator_revision = Some((component.id.clone(), revision));
                }
                ui_kit::property_row_with_label(
                    ui,
                    Text::AnimatorPlaybackSpeed.plain(),
                    |ui, label| {
                        component_field::number_with_suffix(
                            ui,
                            playback_speed,
                            Text::AnimatorPlaybackSpeed,
                            0.01,
                            f32::from_bits(1)..=f32::MAX,
                            "×",
                        )
                        .labelled_by(label)
                        .on_hover_text(Text::AnimatorPlaybackSpeedHint.plain());
                    },
                );
                super::component_root_motion::fields(
                    ui,
                    root_motion,
                    binding,
                    &draft_id,
                    scene_objects,
                );
                let previewed =
                    animation_preview.filter(|preview| preview.component_id == component.id);
                super::component_animator_blend_pad::begin(
                    ui.ctx(),
                    &component.id,
                    previewed.and_then(|preview| preview.blend),
                );
                if let Some(revision) =
                    animator_state_machine_fields(ui, &component.id, binding, state_machine, assets)
                {
                    animator_revision = Some((component.id.clone(), revision));
                }
                let pad_request = super::component_animator_blend_pad::take_request(ui.ctx())
                    .filter(|_| allow_animation_preview && component.enabled);
                if let Some(edit) = component_animation_preview::controls(
                    ui,
                    &component.id,
                    allow_animation_preview
                        && component.enabled
                        && assets.is_some_and(|store| store.clip(&binding.clip).is_some()),
                    animation_preview.filter(|preview| preview.component_id == component.id),
                    state_machine.as_ref(),
                    assets,
                ) {
                    preview_edit = Some(edit);
                }
                if let Some((state, point)) = pad_request {
                    preview_edit =
                        Some(PreviewEdit::BlendPoint(component.id.clone(), state, point));
                }
            }
            Component::Script {
                binding,
                source_kind,
                movement,
            } => {
                binding.enabled = component.enabled;
                if source_kind.is_some() {
                    let id = &binding.source_id;
                    let info = assets.and_then(|store| store.asset_info(id));
                    let filename = info.map_or(id.as_str(), |info| script_filename(&info.source));
                    ui_kit::property_row(ui, Text::ComponentScriptSource.plain(), |ui| {
                        let response = ui.label(filename);
                        if let Some(info) = info {
                            response.on_hover_text(&info.source);
                        }
                    });
                    if assets.and_then(|store| store.ready_script(id)).is_none() {
                        ui.label(Text::ComponentScriptUnavailable.plain());
                    }
                    ui.separator();
                    // One id per Script card: an object can have several.
                    let movement_id = format!("movement-{index}");
                    ui_kit::property_row_with_label(
                        ui,
                        Text::ScriptMovement.plain(),
                        |ui, label| {
                            let focus = super::combo_focus::ComboFocus::capture(ui, &movement_id);
                            let mut selected = false;
                            let response = egui::ComboBox::from_id_salt(&movement_id)
                                .selected_text(match movement {
                                    ScriptMovement::Ordinary => Text::ScriptOrdinary.plain(),
                                    ScriptMovement::KinematicSphere => {
                                        Text::ScriptKinematicSphere.plain()
                                    }
                                })
                                .show_ui(ui, |ui| {
                                    for (mode, text) in [
                                        (ScriptMovement::Ordinary, Text::ScriptOrdinary),
                                        (
                                            ScriptMovement::KinematicSphere,
                                            Text::ScriptKinematicSphere,
                                        ),
                                    ] {
                                        if ui
                                            .selectable_value(movement, mode, text.plain())
                                            .clicked()
                                        {
                                            selected = true;
                                            ui.close();
                                        }
                                    }
                                })
                                .response;
                            focus.restore(ui, &response, selected);
                            response.labelled_by(label);
                        },
                    );
                    if *movement == ScriptMovement::KinematicSphere {
                        ui.weak(Text::ScriptKinematicRequirements.plain());
                        use super::component_workspace::component_sensor::Request;
                        ui.strong(Text::SensorCrossings.plain());
                        for (name, property) in &binding.properties {
                            if let rot_scene::PropertyValue::SensorRef(id) = property {
                                ui.horizontal_wrapped(|ui| {
                                    ui.monospace(format!("host.sensor_crossing({name:?})"));
                                    if ui
                                        .add_enabled(
                                            allow_sound_cues,
                                            egui::Button::new(Text::SensorEdit.plain()),
                                        )
                                        .on_hover_text(id)
                                        .clicked()
                                    {
                                        sensor_binding = Some(Request {
                                            component: component.id.clone(),
                                            name: Some(name.clone()),
                                        });
                                    }
                                });
                            }
                        }
                        if ui
                            .add_enabled(
                                allow_sound_cues
                                    && binding.properties.len() < rot_scene::MAX_PROPERTIES,
                                egui::Button::new(Text::SensorAdd.plain()),
                            )
                            .clicked()
                        {
                            sensor_binding = Some(Request {
                                component: component.id.clone(),
                                name: None,
                            });
                        }
                    }
                    let metadata = property_metadata.get(id).map(|metadata| metadata.as_ref());
                    let declared = metadata
                        .and_then(|metadata| metadata.as_ref().ok())
                        .and_then(Option::as_ref);
                    if let Some(Err(error)) = metadata {
                        ui.add(egui::Label::new(&error.message).truncate())
                            .on_hover_text(&error.message);
                    }
                    let edits = component_declared_properties::controls(
                        ui,
                        &component.id,
                        declared,
                        &mut binding.properties,
                        references,
                        allow_script_properties,
                    );
                    submit |= edits.changed;
                    if let Some(reveal) = edits.reveal {
                        script_reveal = Some(reveal);
                    }
                    if let Some(name) = edits.sound {
                        sound_cue = Some(SoundCueRequest {
                            component: component.id.clone(),
                            name: Some(name),
                        });
                    }
                    if let Some(click) = info.and_then(|info| {
                        editor_script_buttons::show(ui, &script_buttons, &info.source, &draft_id)
                    }) {
                        editor_script = Some(click);
                    }
                    if declared.is_none() {
                        use super::component_workspace::component_property::{
                            self, AddChoice, Kind, Request,
                        };
                        for kind in [Kind::Number, Kind::Bool, Kind::Vec3] {
                            let mut values = binding
                                .properties
                                .iter()
                                .filter(|(_, value)| kind.matches(value))
                                .peekable();
                            if values.peek().is_some() {
                                ui.strong(kind.label().plain());
                            }
                            for (name, value) in values {
                                let value = match value {
                                    rot_scene::PropertyValue::Number(value) => value.to_string(),
                                    rot_scene::PropertyValue::Bool(value) => value.to_string(),
                                    rot_scene::PropertyValue::Vec3([x, y, z]) => {
                                        format!("[{x}, {y}, {z}]")
                                    }
                                    _ => unreachable!(),
                                };
                                ui.horizontal_wrapped(|ui| {
                                    ui.monospace(format!("properties[{name:?}] = {value}"));
                                    if ui
                                        .add_enabled(
                                            allow_script_properties,
                                            egui::Button::new(kind.action(true).plain()),
                                        )
                                        .clicked()
                                    {
                                        script_property = Some(Request {
                                            component: component.id.clone(),
                                            name: Some(name.clone()),
                                            kind,
                                        });
                                    }
                                });
                            }
                        }
                        let mut cues = binding
                            .properties
                            .iter()
                            .filter_map(|(name, value)| {
                                if let rot_scene::PropertyValue::SoundRef(cue) = value {
                                    Some((name, cue))
                                } else {
                                    None
                                }
                            })
                            .peekable();
                        if cues.peek().is_some() {
                            ui.strong(Text::ScriptSoundCues.plain());
                        }
                        for (name, cue) in cues {
                            ui.horizontal_wrapped(|ui| {
                                ui.monospace(format!("host.play_sound({name:?})"));
                                if let Some(wav) = cue.asset_id.as_ref() {
                                    let file = assets
                                        .and_then(|store| store.asset_info(wav))
                                        .map_or(wav.as_str(), |info| script_filename(&info.source));
                                    ui.label(file);
                                }
                                if ui
                                    .add_enabled(
                                        allow_sound_cues,
                                        egui::Button::new(Text::ScriptEditManualCue.plain()),
                                    )
                                    .on_hover_text(name)
                                    .clicked()
                                {
                                    sound_cue = Some(SoundCueRequest {
                                        component: component.id.clone(),
                                        name: Some(name.clone()),
                                    });
                                }
                            });
                        }
                        let has_room = binding.properties.len() < rot_scene::MAX_PROPERTIES;
                        let scope =
                            egui::Id::unique(("manual-property-menu", &draft_id, &component.id));
                        let add = ui
                            .scope_builder(egui::UiBuilder::new().scope_id(scope), |ui| {
                                component_property::add_menu(
                                    ui,
                                    allow_script_properties && has_room,
                                    allow_sound_cues && has_room,
                                )
                            })
                            .inner;
                        if let Some((choice, trigger)) = add {
                            manual_property_menu_focus = Some(trigger);
                            match choice {
                                AddChoice::Value(kind) => {
                                    script_property = Some(Request {
                                        component: component.id.clone(),
                                        name: None,
                                        kind,
                                    });
                                }
                                AddChoice::SoundCue => {
                                    sound_cue = Some(SoundCueRequest {
                                        component: component.id.clone(),
                                        name: None,
                                    });
                                }
                            }
                        }
                    }
                    if let Some(error) = diagnostic
                        .filter(|error| error.binding_id.as_deref() == Some(component.id.as_str()))
                    {
                        let message = &error.message;
                        ui.add(egui::Label::new(message).truncate())
                            .on_hover_text(message);
                    }
                }
            }
            Component::AudioSource(source) => {
                if let Some(target) = component_audio::source_fields(
                    ui,
                    &component.id,
                    source,
                    references,
                    sound_audition,
                    allow_sound_cues,
                ) {
                    script_reveal = Some(target);
                }
            }
            Component::AudioListener | Component::KeepAcrossScenes => {}
            Component::AudioReverbZone(zone) => {
                component_audio::zone_fields(ui, zone, references.audio);
            }
            Component::PostProcessVolume(volume) => {
                super::component_workspace::component_post_volume::fields(ui, volume);
            }
            Component::AnimationPlayer(player) => {
                use super::component_workspace::component_animation_player as card;
                card::settings(ui, &component.id, player, animation_clips);
                // The clip's keys on this object, previewed in the Scene view.
                let preview = (
                    allow_animation_preview && component.enabled,
                    animation_preview.filter(|preview| preview.component_id == component.id),
                );
                let (edit, clip) = card::clip_sheet(
                    ui,
                    &component.id,
                    player,
                    scene_objects.iter().find(|object| object.id == draft_id),
                    scene_objects,
                    animation_clips,
                    preview,
                );
                preview_edit = edit.or(preview_edit.take());
                animation_clip = clip.or(animation_clip.take());
            }
            Component::ParticleSystem(system) => component_particles::fields(
                ui,
                system,
                assets,
                component_particles::Owner {
                    object: &draft_id,
                    component: &component.id,
                    objects: scene_objects,
                },
            ),
            Component::Tilemap(value) => super::component_workspace::component_tilemap::fields(
                ui,
                value,
                assets,
                sorting_layers,
            ),
            Component::SpriteRenderer(sprite) => {
                component_game_ui::sprite_fields(ui, sprite, assets, sorting_layers)
            }
            Component::Water(water) => {
                super::component_workspace::component_water::fields(ui, water, legacy_display)
            }
            Component::Decal(decal) => super::component_workspace::component_decal::fields(
                ui,
                decal,
                assets,
                legacy_display,
                sorting_layers,
            ),
            Component::LineRenderer(line) => {
                super::component_workspace::component_ribbons::line_fields(ui, line);
            }
            Component::TrailRenderer(trail) => {
                super::component_workspace::component_ribbons::trail_fields(ui, trail);
            }
            Component::TwoBoneIk(ik) => super::component_two_bone_ik::fields(
                ui,
                ik,
                &draft_id,
                &component.id,
                scene_objects,
            ),
            Component::Vehicle(vehicle) => super::component_vehicle::fields(
                ui,
                vehicle,
                &draft_id,
                &component.id,
                scene_objects,
            ),
            Component::UiCanvas(value) => component_game_ui::canvas_fields(ui, value),
            Component::UiRect(value) => {
                if driven_by_layout {
                    ui.label(egui::RichText::new(Text::UiLayoutDriven.plain()).weak());
                }
                component_game_ui::rect_fields(ui, value)
            }
            Component::UiText(value) => component_game_ui::text_fields(ui, value),
            Component::UiImage(value) => component_game_ui::image_fields(ui, value, assets),
            Component::UiButton(value) => component_game_ui::button_fields(ui, value),
            Component::UiSlider(value) => component_game_ui::slider_fields(ui, value),
            Component::UiToggle(value) => component_game_ui::toggle_fields(ui, value),
            Component::UiInputField(value) => component_game_ui::input_fields(ui, value),
            Component::UiLayout(value) => component_game_ui::layout_fields(ui, value),
            Component::UiDropdown(value) => component_game_ui::dropdown_fields(ui, value),
            Component::NavArea(value) => {
                super::component_workspace::component_navigation::area_fields(ui, value);
            }
            Component::NavObstacle(value) => {
                super::component_workspace::component_navigation::obstacle_fields(ui, value);
            }
            Component::NavLink(value) => {
                super::component_workspace::component_navigation::link_fields(ui, value);
                super::component_workspace::component_navigation::binding_warnings(
                    ui,
                    &component.id,
                    link_bindings,
                );
            }
            Component::NavAgent(value) => {
                crate::scene_editor::component_workspace::component_navigation::agent_fields(
                    ui, value,
                )
            }
            Component::AiController(value) => {
                super::component_ai_controller::fields(ui, value, scene_objects, &draft_id);
            }
            Component::BehaviorTree(value) => {
                super::component_behavior_tree::fields(ui, value, scene_objects, &draft_id);
            }
            Component::NetSync(value) => {
                crate::scene_editor::component_workspace::component_net_sync::fields(ui, value)
            }
            Component::Timeline(value) if !value.sequence.is_empty() => {
                // A Timeline file scrubs as this scene binds it.
                let preview = (
                    allow_animation_preview && component.enabled,
                    animation_preview.filter(|preview| preview.component_id == component.id),
                );
                preview_edit = super::component_workspace::component_timeline_file::file_fields(
                    ui,
                    &component.id,
                    &draft_id,
                    value,
                    scene_objects,
                    timeline_files,
                    timeline_sequences,
                    preview,
                )
                .or(preview_edit.take());
            }
            Component::Timeline(value) => {
                // The sheet scrubs the tracks in the Scene view without Play.
                let preview = (
                    allow_animation_preview && component.enabled && !value.tracks.is_empty(),
                    animation_preview.filter(|preview| preview.component_id == component.id),
                );
                preview_edit = super::component_workspace::component_timeline::timeline_fields(
                    ui,
                    &component.id,
                    value,
                    scene_objects,
                    preview,
                )
                .or(preview_edit.take());
            }
            Component::Skin { joints, .. } => {
                skin_fields(ui, joints, scene_objects);
            }
        });
        drop(card_scope);
        card.end(ui);
        if title.inner.clicked() {
            if let Some(mut state) = egui::collapsing_header::CollapsingState::load(ui.ctx(), id) {
                state.toggle(ui);
                state.store(ui.ctx());
            }
        }
        if reveal == Some(component.id.as_str()) {
            title.inner.scroll_to_me(Some(egui::Align::Center));
        }
    }
    ComponentEdits {
        editor_script,
        submit,
        menu,
        material: material_request,
        animator_revision,
        animation_preview: preview_edit,
        collider: collider_request,
        collider_fit: fit_request,
        mesh_reveal,
        light_aim,
        script_property,
        manual_property_menu_focus,
        script_reveal,
        sound_cue,
        sensor_binding,
        reflection_probe,
        light_probe,
        animation_clip,
    }
}

pub(super) fn skin_fields(ui: &mut egui::Ui, joints: &[String], scene_objects: &[ObjectNode]) {
    ui_kit::property_row(ui, Text::ComponentJoints.plain(), |ui| {
        ui.label(joints.len().to_string());
    });
    if joints.is_empty() {
        return;
    }

    const LIST_HEIGHT: f32 = 110.0;
    let focus_id = ui.make_persistent_id("skin_joints_keyboard");
    let scroll = egui::ScrollArea::vertical()
        .id_salt("skin_joints_list")
        .max_height(LIST_HEIGHT)
        .auto_shrink([false, true])
        .animated(false);
    let list = ui_kit::visible_scrollbar(ui, scroll, |ui| {
        let (home, end, delta) = if ui.memory(|memory| memory.has_focus(focus_id)) {
            let line = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
            let page = LIST_HEIGHT - line;
            ui.input_mut(|input| {
                let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                let page_up = input.consume_key(egui::Modifiers::NONE, egui::Key::PageUp);
                let page_down = input.consume_key(egui::Modifiers::NONE, egui::Key::PageDown);
                (
                    input.consume_key(egui::Modifiers::NONE, egui::Key::Home),
                    input.consume_key(egui::Modifiers::NONE, egui::Key::End),
                    line * (i32::from(up) - i32::from(down)) as f32
                        + page * (i32::from(page_up) - i32::from(page_down)) as f32,
                )
            })
        } else {
            (false, false, 0.0)
        };
        if home {
            ui.scroll_to_cursor(Some(egui::Align::Min));
        } else if delta != 0.0 {
            ui.scroll_with_delta(egui::vec2(0.0, delta));
        }
        for (slot, joint_id) in joints.iter().enumerate() {
            let label = scene_objects
                .iter()
                .find(|object| object.id == *joint_id)
                .map_or(joint_id.as_str(), |object| object.name.as_str());
            ui.horizontal(|ui| {
                ui.weak(format!("{slot}:"));
                ui.add(egui::Label::new(label).truncate())
                    .on_hover_text(joint_id);
            });
        }
        if end {
            ui.scroll_to_cursor(Some(egui::Align::Max));
        }
    });
    if list.content_size.y > list.inner_rect.height() {
        let focus = ui.interact(
            list.inner_rect.expand(ui_kit::tokens::SPACE_XXS),
            focus_id,
            egui::Sense::focusable_noninteractive(),
        );
        focus.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::List,
                focus.enabled(),
                Text::ComponentJoints.plain(),
            )
        });
        if focus.gained_focus() {
            focus.scroll_to_me(None);
        }
        if focus.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    focus_id,
                    egui::EventFilter {
                        vertical_arrows: true,
                        ..Default::default()
                    },
                );
            });
        }
        crate::editor_theme::paint_focus_ring(ui, &focus);
    }
}

fn animator_start_fields(
    ui: &mut egui::Ui,
    start: &mut AnimatorStart,
    actions: &rot_scene::input::ActionMap,
) {
    let buttons = || {
        actions.iter().filter(|(_, definition)| {
            matches!(definition.kind, rot_scene::input::ActionKind::Button { .. })
        })
    };
    let first = buttons().next().map(|(id, _)| id);
    ui_kit::property_row_with_label(ui, Text::AnimatorStartPlayback.plain(), |ui, label| {
        let focus = super::combo_focus::ComboFocus::capture(ui, "animator_start_playback");
        let mut selected = false;
        let on_play = start.is_on_play();
        let response = egui::ComboBox::from_id_salt("animator_start_playback")
            .selected_text(
                if on_play {
                    Text::AnimatorOnPlay
                } else {
                    Text::AnimatorOnButton
                }
                .plain(),
            )
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(on_play, Text::AnimatorOnPlay.plain())
                    .clicked()
                {
                    *start = AnimatorStart::OnPlay {};
                    selected = true;
                    ui.close();
                }
                if ui
                    .add_enabled(
                        first.is_some(),
                        egui::Button::selectable(!on_play, Text::AnimatorOnButton.plain()),
                    )
                    .on_disabled_hover_text(Text::AnimatorCreateButton.plain())
                    .clicked()
                {
                    if on_play {
                        *start = AnimatorStart::OnButtonPress {
                            action_id: first.unwrap().clone(),
                        };
                    }
                    selected = true;
                    ui.close();
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    let AnimatorStart::OnButtonPress { action_id } = start else {
        return;
    };
    ui_kit::property_row_with_label(ui, Text::AnimatorButton.plain(), |ui, label| {
        let focus = super::combo_focus::ComboFocus::capture(ui, "animator_button");
        let mut selected = false;
        let response = egui::ComboBox::from_id_salt("animator_button")
            .selected_text(
                actions
                    .get(action_id)
                    .and_then(|action| action.label.as_deref())
                    .unwrap_or(action_id),
            )
            .show_ui(ui, |ui| {
                for (id, action) in buttons() {
                    if ui
                        .selectable_label(action_id == id, action.label.as_deref().unwrap_or(id))
                        .on_hover_text(id)
                        .clicked()
                    {
                        action_id.clone_from(id);
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    if !buttons().any(|(id, _)| id == action_id) {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("Button {action_id:?} is unavailable."),
        );
    }
}

fn animator_fields(
    ui: &mut egui::Ui,
    binding: &mut rot_scene::AnimationBinding,
    assets: Option<&rot_assets::AssetStore>,
) -> Option<u64> {
    let mut draft_revision = None;
    let source = assets.and_then(|store| store.clip_owner(&binding.clip));
    if let Some((model, name)) = source {
        let duration = model.clips[name].duration;
        ui_kit::property_row_with_label(ui, Text::Clip.plain(), |ui, label| {
            let focus = super::combo_focus::ComboFocus::capture(ui, "animator_clip");
            let mut selected = false;
            let response = egui::ComboBox::from_id_salt("animator_clip")
                .selected_text(format!("{name} ({duration:.2} s)"))
                .show_ui(ui, |ui| {
                    for (name, clip) in &model.clips {
                        let covered = clip
                            .targets
                            .iter()
                            .all(|target| binding.targets.contains_key(&target.node));
                        let row = egui::Button::selectable(
                            binding.clip == clip.id,
                            format!("{name} ({:.2} s)", clip.duration),
                        );
                        if ui
                            .add_enabled(covered, row)
                            .on_disabled_hover_text(Text::AnimatorMissingTargets.plain())
                            .clicked()
                        {
                            if binding.clip != clip.id {
                                binding.clip.clone_from(&clip.id);
                            }
                            draft_revision = assets.map(rot_assets::AssetStore::revision);
                            selected = true;
                            ui.close();
                        }
                    }
                });
            focus.restore(ui, &response.response, selected);
            response.response.labelled_by(label);
        });
    } else {
        ui.colored_label(
            ui.visuals().warn_fg_color,
            Text::AnimatorClipUnavailable.plain(),
        );
    }
    ui.checkbox(&mut binding.looping, Text::Loop.plain())
        .on_hover_text(Text::AnimationRepeatTheClipOtherwise.plain());
    draft_revision
}

pub(super) fn sanitize_animator_name(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .scan(0, |bytes, c| {
            *bytes += c.len_utf8();
            (*bytes <= MAX_ANIMATOR_NAME_LEN).then_some(c)
        })
        .collect();
    if cleaned.trim().is_empty() {
        fallback.to_owned()
    } else {
        cleaned.trim().to_owned()
    }
}

fn unique_state_name(existing: &[AnimatorState], base: &str) -> String {
    let base = sanitize_animator_name(base, "State");
    if !existing.iter().any(|s| s.name == base) {
        return base;
    }
    let stem: String = base
        .chars()
        .take(MAX_ANIMATOR_NAME_LEN.saturating_sub(4))
        .collect();
    for i in 2.. {
        let candidate = format!("{stem}_{i}");
        if !existing.iter().any(|s| s.name == candidate) {
            return candidate;
        }
    }
    unreachable!()
}

fn default_condition_for(param_name: &str, param: &AnimatorParam) -> AnimatorCondition {
    match param {
        AnimatorParam::Bool { .. } => AnimatorCondition::IsTrue {
            parameter: param_name.to_owned(),
        },
        AnimatorParam::Float { .. } => AnimatorCondition::FloatGreater {
            parameter: param_name.to_owned(),
            value: 0.5,
        },
        AnimatorParam::Int { .. } => AnimatorCondition::IntEquals {
            parameter: param_name.to_owned(),
            value: 0,
        },
        AnimatorParam::Trigger {} => AnimatorCondition::Triggered {
            parameter: param_name.to_owned(),
        },
    }
}

fn condition_op_label(cond: &AnimatorCondition) -> &'static str {
    match cond {
        AnimatorCondition::IsTrue { .. } => "is true",
        AnimatorCondition::IsFalse { .. } => "is false",
        AnimatorCondition::Triggered { .. } => "triggered",
        AnimatorCondition::FloatGreater { .. } | AnimatorCondition::IntGreater { .. } => ">",
        AnimatorCondition::FloatLess { .. } | AnimatorCondition::IntLess { .. } => "<",
        AnimatorCondition::IntEquals { .. } => "==",
        AnimatorCondition::IntNotEquals { .. } => "!=",
    }
}

fn animator_state_machine_fields(
    ui: &mut egui::Ui,
    component_id: &str,
    binding: &rot_scene::AnimationBinding,
    state_machine: &mut Option<AnimatorStateMachine>,
    assets: Option<&rot_assets::AssetStore>,
) -> Option<u64> {
    let mut draft_revision = None;
    let source = assets.and_then(|store| store.clip_owner(&binding.clip));
    let compatible_clips: Vec<(String, String, f32)> = if let Some((model, _)) = source {
        model
            .clips
            .iter()
            .filter(|(_, clip)| {
                clip.targets
                    .iter()
                    .all(|target| binding.targets.contains_key(&target.node))
            })
            .map(|(name, clip)| (name.clone(), clip.id.clone(), clip.duration))
            .collect()
    } else {
        Vec::new()
    };

    let Some(sm) = state_machine else {
        if ui.button(Text::AnimatorAddStateMachine.plain()).clicked() {
            let mut states = Vec::new();
            for (name, clip_id, _) in compatible_clips.iter().take(MAX_ANIMATOR_STATES) {
                let state_name = unique_state_name(&states, name);
                states.push(AnimatorState {
                    name: state_name,
                    clip: clip_id.clone(),
                    blend: None,
                    events: Vec::new(),
                    looping: binding.looping,
                    speed: 1.0,
                });
            }
            if states.is_empty() {
                states.push(AnimatorState {
                    name: "Idle".into(),
                    clip: binding.clip.clone(),
                    blend: None,
                    events: Vec::new(),
                    looping: binding.looping,
                    speed: 1.0,
                });
            }
            let entry_state = states[0].name.clone();
            *state_machine = Some(AnimatorStateMachine {
                entry_state,
                parameters: BTreeMap::new(),
                states,
                transitions: Vec::new(),
                layers: Vec::new(),
            });
            draft_revision = assets.map(rot_assets::AssetStore::revision);
        }
        return draft_revision;
    };

    let mut remove_sm = false;
    egui::CollapsingHeader::new(Text::AnimatorStateMachine.plain())
        .id_salt((component_id, "state_machine"))
        .default_open(true)
        .show(ui, |ui| {
            // Entry State
            ui_kit::property_row_with_label(ui, Text::AnimatorEntryState.plain(), |ui, label| {
                let salt = format!("{component_id}_sm_entry_state");
                let focus = super::combo_focus::ComboFocus::capture(ui, &salt);
                let mut selected = false;
                let response = egui::ComboBox::from_id_salt(&salt)
                    .selected_text(&sm.entry_state)
                    .show_ui(ui, |ui| {
                        for state in &sm.states {
                            if ui
                                .selectable_label(sm.entry_state == state.name, &state.name)
                                .clicked()
                            {
                                sm.entry_state.clone_from(&state.name);
                                selected = true;
                                ui.close();
                            }
                        }
                    });
                focus.restore(ui, &response.response, selected);
                response.response.labelled_by(label);
            });

            // Parameters
            egui::CollapsingHeader::new(format!(
                "{} ({})",
                Text::AnimatorParameters.plain(),
                sm.parameters.len()
            ))
            .id_salt((component_id, "sm_params"))
            .default_open(true)
            .show(ui, |ui| {
                let param_names: Vec<String> = sm.parameters.keys().cloned().collect();
                let mut remove_param: Option<String> = None;
                let blend_parameters: BTreeSet<_> = sm
                    .states
                    .iter()
                    .filter_map(|state| state.blend.as_ref())
                    .flat_map(|blend| {
                        std::iter::once(blend.parameter.as_str())
                            .chain(blend.parameter_y.as_deref())
                    })
                    .collect();
                let layer_parameters: BTreeSet<_> = sm
                    .layers
                    .iter()
                    .filter_map(|layer| layer.weight_parameter.as_deref())
                    .collect();
                for name in &param_names {
                    let Some(param) = sm.parameters.get_mut(name) else {
                        continue;
                    };
                    ui.horizontal(|ui| {
                        ui.label(name);
                        match param {
                            AnimatorParam::Bool { default } => {
                                ui.weak("Bool");
                                ui.checkbox(default, "");
                            }
                            AnimatorParam::Float { default } => {
                                ui.weak("Float");
                                component_field::number(
                                    ui,
                                    default,
                                    Text::AnimatorParameters,
                                    0.05,
                                    f32::MIN..=f32::MAX,
                                );
                            }
                            AnimatorParam::Int { default } => {
                                ui.weak("Int");
                                component_field::number(
                                    ui,
                                    default,
                                    Text::AnimatorParameters,
                                    0.2,
                                    i32::MIN..=i32::MAX,
                                );
                            }
                            AnimatorParam::Trigger {} => {
                                ui.weak("Trigger");
                            }
                        }
                        let in_use = if blend_parameters.contains(name.as_str()) {
                            Some(Text::AnimatorBlendParameterInUse)
                        } else if layer_parameters.contains(name.as_str()) {
                            Some(Text::AnimatorLayerParameterInUse)
                        } else {
                            None
                        };
                        let remove = ui.add_enabled(in_use.is_none(), egui::Button::new("×"));
                        if let Some(reason) = in_use {
                            remove.on_disabled_hover_text(reason.plain());
                        } else if remove.clicked() {
                            remove_param = Some(name.clone());
                        }
                    });
                }
                if let Some(removed) = remove_param {
                    sm.parameters.remove(&removed);
                    for transition in &mut sm.transitions {
                        transition
                            .conditions
                            .retain(|cond| cond.parameter() != removed);
                        if transition.conditions.is_empty() && !transition.has_exit_time {
                            transition.has_exit_time = true;
                        }
                    }
                }
                if sm.parameters.len() < MAX_ANIMATOR_PARAMS {
                    let draft_id = ui.make_persistent_id((component_id, "new_param_draft"));
                    let (mut new_name, mut kind_idx) = ui
                        .data_mut(|d| d.get_temp::<(String, usize)>(draft_id))
                        .unwrap_or_default();
                    let mut submit = false;
                    ui.horizontal(|ui| {
                        let id = ui.next_auto_id();
                        let cancelled = component_field::cancel(ui, id);
                        if cancelled {
                            new_name.clear();
                        }
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut new_name)
                                .id(id)
                                .desired_width(92.0)
                                .hint_text(Text::AnimatorParameterNameHint.plain()),
                        );
                        component_field::remember_input(&edit);
                        if !cancelled && enter_commits(ui, &edit) {
                            submit = true;
                        }
                        const KINDS: [&str; 4] = ["Float", "Bool", "Int", "Trigger"];
                        egui::ComboBox::from_id_salt((component_id, "new_param_kind"))
                            .selected_text(KINDS[kind_idx.min(3)])
                            .width(68.0)
                            .show_ui(ui, |ui| {
                                for (idx, label) in KINDS.iter().enumerate() {
                                    ui.selectable_value(&mut kind_idx, idx, *label);
                                }
                            });
                        let trimmed = new_name.trim();
                        let valid_new = !trimmed.is_empty()
                            && trimmed.len() <= MAX_ANIMATOR_NAME_LEN
                            && !trimmed.chars().any(char::is_control)
                            && !sm.parameters.contains_key(trimmed);
                        if ui
                            .add_enabled(valid_new, egui::Button::new("+"))
                            .on_hover_text(Text::AnimatorAddParameter.plain())
                            .clicked()
                        {
                            submit = true;
                        }
                        if submit && valid_new {
                            let param = match kind_idx {
                                1 => AnimatorParam::Bool { default: false },
                                2 => AnimatorParam::Int { default: 0 },
                                3 => AnimatorParam::Trigger {},
                                _ => AnimatorParam::Float { default: 0.0 },
                            };
                            sm.parameters.insert(trimmed.to_owned(), param);
                            new_name.clear();
                        }
                    });
                    ui.data_mut(|d| d.insert_temp(draft_id, (new_name, kind_idx)));
                }
            });

            if super::component_animator_layers::fields(
                ui,
                component_id,
                sm,
                binding,
                source.map(|(model, _)| model),
                &compatible_clips,
            ) {
                draft_revision = assets.map(rot_assets::AssetStore::revision);
            }

            // States
            egui::CollapsingHeader::new(format!(
                "{} ({})",
                Text::AnimatorStates.plain(),
                sm.states.len()
            ))
            .id_salt((component_id, "sm_states"))
            .default_open(true)
            .show(ui, |ui| {
                let mut remove_state: Option<usize> = None;
                let mut pending_rename: Option<(usize, String)> = None;
                let state_count = sm.states.len();
                let float_parameters: Vec<_> = sm
                    .parameters
                    .iter()
                    .filter_map(|(name, param)| {
                        matches!(param, AnimatorParam::Float { .. }).then_some(name.as_str())
                    })
                    .collect();
                let float_defaults: std::collections::BTreeMap<&str, f32> = sm
                    .parameters
                    .iter()
                    .filter_map(|(name, param)| match param {
                        AnimatorParam::Float { default } => Some((name.as_str(), *default)),
                        _ => None,
                    })
                    .collect();
                for (state_idx, state) in sm.states.iter_mut().enumerate() {
                    ui.push_id(("sm_state_row", state_idx), |ui| {
                        ui.group(|ui| {
                            ui.horizontal(|ui| {
                                let mut name = state.name.clone();
                                component_field::text(ui, &mut name, |edit| {
                                    edit.desired_width(88.0)
                                });
                                let candidate = sanitize_animator_name(&name, &state.name);
                                if candidate != state.name {
                                    pending_rename = Some((state_idx, candidate));
                                }
                                if ui
                                    .add_enabled(state_count > 1, egui::Button::new("×"))
                                    .clicked()
                                {
                                    remove_state = Some(state_idx);
                                }
                            });
                            if super::component_animator_motion::fields(
                                ui,
                                state,
                                &float_parameters,
                                &float_defaults,
                                &compatible_clips,
                            ) {
                                draft_revision = assets.map(rot_assets::AssetStore::revision);
                            }
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut state.looping, Text::Loop.plain());
                                ui.label(Text::AnimatorPlaybackSpeed.plain());
                                component_field::number_with_suffix(
                                    ui,
                                    &mut state.speed,
                                    Text::AnimatorPlaybackSpeed,
                                    0.05,
                                    0.01..=100.0,
                                    "×",
                                );
                            });
                        });
                    });
                }
                if let Some((idx, new_name)) = pending_rename {
                    if !sm
                        .states
                        .iter()
                        .enumerate()
                        .any(|(i, s)| i != idx && s.name == new_name)
                    {
                        let old_name = sm.states[idx].name.clone();
                        sm.states[idx].name.clone_from(&new_name);
                        if sm.entry_state == old_name {
                            sm.entry_state.clone_from(&new_name);
                        }
                        for transition in &mut sm.transitions {
                            if transition.from.as_deref() == Some(old_name.as_str()) {
                                transition.from = Some(new_name.clone());
                            }
                            if transition.to == old_name {
                                transition.to.clone_from(&new_name);
                            }
                        }
                        let rm_id = ui.make_persistent_id((component_id, "state_rename", idx));
                        ui.data_mut(|d| {
                            d.remove::<String>(rm_id);
                        });
                    }
                }
                if let Some(idx) = remove_state {
                    draft_revision = assets.map(rot_assets::AssetStore::revision);
                    let removed = sm.states.remove(idx);
                    if sm.entry_state == removed.name {
                        sm.entry_state = sm.states[0].name.clone();
                    }
                    sm.transitions.retain(|t| {
                        t.from.as_deref() != Some(removed.name.as_str()) && t.to != removed.name
                    });
                    let rm_ids: Vec<_> = (0..=sm.states.len())
                        .map(|i| ui.make_persistent_id((component_id, "state_rename", i)))
                        .collect();
                    ui.data_mut(|d| {
                        for id in rm_ids {
                            d.remove::<String>(id);
                        }
                    });
                }
                if ui
                    .add_enabled(
                        sm.states.len() < MAX_ANIMATOR_STATES,
                        egui::Button::new(format!("+ {}", Text::AnimatorAddState.plain())),
                    )
                    .clicked()
                {
                    let (clip_id, base_name) = compatible_clips
                        .first()
                        .map(|(n, id, _)| (id.clone(), n.clone()))
                        .unwrap_or_else(|| (binding.clip.clone(), "State".into()));
                    let name = unique_state_name(&sm.states, &base_name);
                    sm.states.push(AnimatorState {
                        name,
                        clip: clip_id,
                        blend: None,
                        events: Vec::new(),
                        looping: true,
                        speed: 1.0,
                    });
                    draft_revision = assets.map(rot_assets::AssetStore::revision);
                }
            });

            // Transitions
            egui::CollapsingHeader::new(format!(
                "{} ({})",
                Text::AnimatorTransitions.plain(),
                sm.transitions.len()
            ))
            .id_salt((component_id, "sm_transitions"))
            .default_open(true)
            .show(ui, |ui| {
                let mut remove_transition: Option<usize> = None;
                let param_list: Vec<(String, AnimatorParam)> = sm
                    .parameters
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                for (t_idx, transition) in sm.transitions.iter_mut().enumerate() {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            let from_label = transition
                                .from
                                .as_deref()
                                .unwrap_or(Text::AnimatorAnyState.plain());
                            egui::ComboBox::from_id_salt((component_id, "tr_from", t_idx))
                                .selected_text(from_label)
                                .width(84.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(
                                            transition.from.is_none(),
                                            Text::AnimatorAnyState.plain(),
                                        )
                                        .clicked()
                                    {
                                        transition.from = None;
                                        ui.close();
                                    }
                                    for st in &sm.states {
                                        if st.name != transition.to
                                            && ui
                                                .selectable_label(
                                                    transition.from.as_deref()
                                                        == Some(st.name.as_str()),
                                                    &st.name,
                                                )
                                                .clicked()
                                        {
                                            transition.from = Some(st.name.clone());
                                            ui.close();
                                        }
                                    }
                                });
                            ui.label("->");
                            egui::ComboBox::from_id_salt((component_id, "tr_to", t_idx))
                                .selected_text(&transition.to)
                                .width(84.0)
                                .show_ui(ui, |ui| {
                                    for st in &sm.states {
                                        if transition.from.as_deref() != Some(st.name.as_str())
                                            && ui
                                                .selectable_label(
                                                    transition.to == st.name,
                                                    &st.name,
                                                )
                                                .clicked()
                                        {
                                            transition.to.clone_from(&st.name);
                                            ui.close();
                                        }
                                    }
                                });
                            if ui.small_button("×").clicked() {
                                remove_transition = Some(t_idx);
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(Text::AnimatorTransitionDuration.plain());
                            component_field::number_with_suffix(
                                ui,
                                &mut transition.duration,
                                Text::AnimatorTransitionDuration,
                                0.02,
                                0.0..=MAX_TRANSITION_DURATION_SECS,
                                " s",
                            );
                            let can_disable_exit = !transition.conditions.is_empty();
                            ui.add_enabled(
                                can_disable_exit || !transition.has_exit_time,
                                egui::Checkbox::new(
                                    &mut transition.has_exit_time,
                                    Text::AnimatorHasExitTime.plain(),
                                ),
                            );
                            if transition.has_exit_time {
                                component_field::number(
                                    ui,
                                    &mut transition.exit_time,
                                    Text::AnimatorHasExitTime,
                                    0.02,
                                    0.0..=1.0,
                                );
                            }
                        });
                        let mut remove_cond: Option<usize> = None;
                        for (c_idx, cond) in transition.conditions.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                let current_param = cond.parameter().to_owned();
                                egui::ComboBox::from_id_salt((
                                    component_id,
                                    "tr_c_param",
                                    t_idx,
                                    c_idx,
                                ))
                                .selected_text(&current_param)
                                .width(76.0)
                                .show_ui(ui, |ui| {
                                    for (pname, pdef) in &param_list {
                                        if ui
                                            .selectable_label(pname == &current_param, pname)
                                            .clicked()
                                        {
                                            if pname != &current_param {
                                                *cond = default_condition_for(pname, pdef);
                                            }
                                            ui.close();
                                        }
                                    }
                                });
                                let param_def = sm.parameters.get(cond.parameter());
                                egui::ComboBox::from_id_salt((
                                    component_id,
                                    "tr_c_op",
                                    t_idx,
                                    c_idx,
                                ))
                                .selected_text(condition_op_label(cond))
                                .width(68.0)
                                .show_ui(ui, |ui| match param_def {
                                    Some(AnimatorParam::Bool { .. }) => {
                                        let p = cond.parameter().to_owned();
                                        if ui
                                            .selectable_label(
                                                matches!(cond, AnimatorCondition::IsTrue { .. }),
                                                "is true",
                                            )
                                            .clicked()
                                        {
                                            *cond = AnimatorCondition::IsTrue { parameter: p };
                                            ui.close();
                                        } else if ui
                                            .selectable_label(
                                                matches!(cond, AnimatorCondition::IsFalse { .. }),
                                                "is false",
                                            )
                                            .clicked()
                                        {
                                            *cond = AnimatorCondition::IsFalse {
                                                parameter: cond.parameter().to_owned(),
                                            };
                                            ui.close();
                                        }
                                    }
                                    Some(AnimatorParam::Float { .. }) => {
                                        let p = cond.parameter().to_owned();
                                        let current = match cond {
                                            AnimatorCondition::FloatGreater { value, .. }
                                            | AnimatorCondition::FloatLess { value, .. } => *value,
                                            _ => 0.0,
                                        };
                                        if ui
                                            .selectable_label(
                                                matches!(
                                                    cond,
                                                    AnimatorCondition::FloatGreater { .. }
                                                ),
                                                ">",
                                            )
                                            .clicked()
                                        {
                                            *cond = AnimatorCondition::FloatGreater {
                                                parameter: p,
                                                value: current,
                                            };
                                            ui.close();
                                        } else if ui
                                            .selectable_label(
                                                matches!(cond, AnimatorCondition::FloatLess { .. }),
                                                "<",
                                            )
                                            .clicked()
                                        {
                                            *cond = AnimatorCondition::FloatLess {
                                                parameter: p,
                                                value: current,
                                            };
                                            ui.close();
                                        }
                                    }
                                    Some(AnimatorParam::Int { .. }) => {
                                        let p = cond.parameter().to_owned();
                                        let current = match cond {
                                            AnimatorCondition::IntEquals { value, .. }
                                            | AnimatorCondition::IntNotEquals { value, .. }
                                            | AnimatorCondition::IntGreater { value, .. }
                                            | AnimatorCondition::IntLess { value, .. } => *value,
                                            _ => 0,
                                        };
                                        for (label, candidate) in [
                                            (
                                                "==",
                                                AnimatorCondition::IntEquals {
                                                    parameter: p.clone(),
                                                    value: current,
                                                },
                                            ),
                                            (
                                                "!=",
                                                AnimatorCondition::IntNotEquals {
                                                    parameter: p.clone(),
                                                    value: current,
                                                },
                                            ),
                                            (
                                                ">",
                                                AnimatorCondition::IntGreater {
                                                    parameter: p.clone(),
                                                    value: current,
                                                },
                                            ),
                                            (
                                                "<",
                                                AnimatorCondition::IntLess {
                                                    parameter: p,
                                                    value: current,
                                                },
                                            ),
                                        ] {
                                            if ui
                                                .selectable_label(cond == &candidate, label)
                                                .clicked()
                                            {
                                                *cond = candidate;
                                                ui.close();
                                            }
                                        }
                                    }
                                    Some(AnimatorParam::Trigger {}) | None => {}
                                });
                                match cond {
                                    AnimatorCondition::FloatGreater { value, .. }
                                    | AnimatorCondition::FloatLess { value, .. } => {
                                        component_field::number(
                                            ui,
                                            value,
                                            Text::AnimatorConditions,
                                            0.05,
                                            f32::MIN..=f32::MAX,
                                        );
                                    }
                                    AnimatorCondition::IntEquals { value, .. }
                                    | AnimatorCondition::IntNotEquals { value, .. }
                                    | AnimatorCondition::IntGreater { value, .. }
                                    | AnimatorCondition::IntLess { value, .. } => {
                                        component_field::number(
                                            ui,
                                            value,
                                            Text::AnimatorConditions,
                                            0.2,
                                            i32::MIN..=i32::MAX,
                                        );
                                    }
                                    AnimatorCondition::IsTrue { .. }
                                    | AnimatorCondition::IsFalse { .. }
                                    | AnimatorCondition::Triggered { .. } => {}
                                }
                                if ui.small_button("×").clicked() {
                                    remove_cond = Some(c_idx);
                                }
                            });
                        }
                        if let Some(c_idx) = remove_cond {
                            transition.conditions.remove(c_idx);
                            if transition.conditions.is_empty() && !transition.has_exit_time {
                                transition.has_exit_time = true;
                            }
                        }
                        if ui
                            .add_enabled(
                                !param_list.is_empty()
                                    && transition.conditions.len() < MAX_TRANSITION_CONDITIONS,
                                egui::Button::new(format!(
                                    "+ {}",
                                    Text::AnimatorAddCondition.plain()
                                )),
                            )
                            .clicked()
                        {
                            if let Some((pname, pdef)) = param_list.first() {
                                transition
                                    .conditions
                                    .push(default_condition_for(pname, pdef));
                            }
                        }
                    });
                }
                if let Some(t_idx) = remove_transition {
                    sm.transitions.remove(t_idx);
                }
                let can_add_transition = sm.transitions.len() < MAX_ANIMATOR_TRANSITIONS
                    && (sm.states.len() >= 2 || !sm.parameters.is_empty());
                if ui
                    .add_enabled(
                        can_add_transition,
                        egui::Button::new(format!("+ {}", Text::AnimatorAddTransition.plain())),
                    )
                    .clicked()
                {
                    if sm.states.len() >= 2 {
                        sm.transitions.push(AnimatorTransition {
                            from: Some(sm.states[0].name.clone()),
                            to: sm.states[1].name.clone(),
                            duration: 0.2,
                            has_exit_time: true,
                            exit_time: 1.0,
                            conditions: Vec::new(),
                        });
                    } else if let Some((pname, pdef)) = sm.parameters.iter().next() {
                        sm.transitions.push(AnimatorTransition {
                            from: None,
                            to: sm.states[0].name.clone(),
                            duration: 0.2,
                            has_exit_time: false,
                            exit_time: 1.0,
                            conditions: vec![default_condition_for(pname, pdef)],
                        });
                    }
                }
            });

            if ui
                .button(Text::AnimatorRemoveStateMachine.plain())
                .clicked()
            {
                remove_sm = true;
            }
        });
    if remove_sm {
        *state_machine = None;
        draft_revision = assets.map(rot_assets::AssetStore::revision);
    }
    draft_revision
}

pub(super) fn geometry_name<'a>(geometry: &'a Geometry, asset_browser: &'a Browser) -> &'a str {
    match geometry {
        Geometry::Cube => Action::CreateCube.label(),
        Geometry::Primitive { shape } => shape.label(),
        Geometry::Imported { asset } => asset_browser.imported_mesh_label(asset).unwrap_or(asset),
    }
}

pub(super) fn geometry_choices(meshes: &rot_app::MeshMap) -> impl Iterator<Item = Geometry> + '_ {
    std::iter::once(Geometry::Cube)
        .chain(
            Primitive::ALL
                .into_iter()
                .map(|shape| Geometry::Primitive { shape }),
        )
        .chain(
            meshes
                .keys()
                .map(|id| Geometry::Imported { asset: id.clone() }),
        )
}

pub(super) fn material_asset_display_name(file: &rot_assets::MaterialFile) -> String {
    // An instance has its own name; it does not take its parent's.
    if let Ok(document) = rot_scene::MaterialDocument::read_json(&file.bytes) {
        if let Some(name) = document.name() {
            return name.to_owned();
        }
    }
    file.source
        .rsplit('/')
        .next()
        .and_then(|leaf| leaf.strip_suffix(rot_assets::MATERIAL_EXTENSION))
        .unwrap_or(&file.source)
        .to_owned()
}

#[allow(clippy::too_many_arguments)]
fn mesh_fields(
    ui: &mut egui::Ui,
    geometry: &mut Geometry,
    material: &mut Option<String>,
    meshes: &rot_app::MeshMap,
    assets: Option<&rot_assets::AssetStore>,
    asset_browser: &Browser,
    materials: &BTreeMap<String, OpaqueMaterial>,
    material_files: &BTreeMap<String, rot_assets::MaterialFile>,
    allow_reveal: bool,
) -> Option<String> {
    ui_kit::property_row(ui, Text::ComponentGeometry.plain(), |ui| {
        let prior = geometry.clone();
        let field = egui::ComboBox::from_id_salt("geometry")
            .width(ui.available_width())
            .truncate()
            .selected_text(geometry_name(geometry, asset_browser))
            .show_ui(ui, |ui| {
                for choice in geometry_choices(meshes) {
                    let label = geometry_name(&choice, asset_browser).to_owned();
                    ui.selectable_value(geometry, choice, label);
                }
            })
            .response
            .on_hover_text(geometry_name(geometry, asset_browser));
        use super::component_workspace::asset_panel::AssetDrag;
        if let Some(choice) = field
            .dnd_hover_payload::<AssetDrag>()
            .and_then(|drag| drag.geometry(assets, meshes))
            .filter(|_| AssetDrag::released(ui, &field).is_some())
        {
            *geometry = choice;
        }
        if *geometry != prior {
            component_field::note(ui, Text::ComponentGeometry);
        }
    });
    let reveal = if let Geometry::Imported { asset } = geometry {
        ui.add_enabled(
            allow_reveal,
            egui::Button::new(Text::AssetRevealInAssets.plain()),
        )
        .on_disabled_hover_text(Text::AssetRevealMeshFinishEdit.plain())
        .clicked()
        .then(|| asset.clone())
    } else {
        None
    };
    ui_kit::property_row(ui, Text::ComponentMaterial.plain(), |ui| {
        let prior = material.clone();
        let selected: std::borrow::Cow<'_, str> = material.as_deref().map_or_else(
            || Text::ComponentNoMaterial.plain().into(),
            |id| {
                if let Some(name) = materials
                    .get(id)
                    .and_then(|surface| surface.name.as_deref())
                {
                    name.into()
                } else if let Some(file) = material_files.get(id) {
                    material_asset_display_name(file).into()
                } else {
                    id.into()
                }
            },
        );
        let field = egui::ComboBox::from_id_salt("material")
            .width(ui.available_width())
            .truncate()
            .selected_text(selected.as_ref())
            .show_ui(ui, |ui| {
                ui.selectable_value(material, None, Text::ComponentNoMaterial.plain());
                for (id, surface) in materials {
                    let hover = material_files
                        .get(id)
                        .map_or(id.as_str(), |file| file.source.as_str());
                    ui.selectable_value(
                        material,
                        Some(id.clone()),
                        surface.name.as_deref().unwrap_or(id),
                    )
                    .on_hover_text(hover);
                }
                for (id, file) in material_files {
                    if !materials.contains_key(id) {
                        ui.selectable_value(
                            material,
                            Some(id.clone()),
                            material_asset_display_name(file),
                        )
                        .on_hover_text(&file.source);
                    }
                }
            })
            .response;
        use super::component_workspace::asset_panel::AssetDrag;
        if let Some(choice) = field
            .dnd_hover_payload::<AssetDrag>()
            .and_then(|drag| drag.material(assets, material_files))
            .filter(|_| AssetDrag::released(ui, &field).is_some())
        {
            *material = Some(choice);
        }
        if *material != prior {
            component_field::note(ui, Text::ComponentMaterial);
        }
    });
    reveal
}

pub(super) fn light_fields(
    ui: &mut egui::Ui,
    color: &mut [f32; 3],
    intensity: &mut f32,
    kind: &mut LightKind,
) -> bool {
    ui_kit::property_row_with_label(ui, Text::Color.plain(), |ui, label| {
        let mut picked = *color;
        if ui
            .color_edit_button_rgb(&mut picked)
            .labelled_by(label)
            .on_hover_text(Text::Color.plain())
            .changed()
        {
            *color = picked;
            component_field::note(ui, Text::Color);
        }
    });
    let submit = number_field(
        ui,
        Text::Intensity,
        intensity,
        0.01,
        0.0..=16.0,
        Text::DiffuseIntensity0To16,
    );
    submit
        | match kind {
            LightKind::Point { range, shadow } => {
                light_range(ui, range) | local_shadow_fields(ui, shadow)
            }
            LightKind::Spot {
                range,
                inner_degrees,
                outer_degrees,
                shadow,
            } => {
                light_range(ui, range)
                    | number_field(
                        ui,
                        Text::SpotInnerAngle,
                        inner_degrees,
                        0.25,
                        0.0..=90.0,
                        Text::SpotConeHint,
                    )
                    | number_field(
                        ui,
                        Text::SpotOuterAngle,
                        outer_degrees,
                        0.25,
                        0.0..=90.0,
                        Text::SpotConeHint,
                    )
                    | local_shadow_fields(ui, shadow)
            }
            LightKind::Directional { shadow } => shadow_fields(ui, shadow),
        }
}

fn light_range(ui: &mut egui::Ui, range: &mut f32) -> bool {
    number_field(
        ui,
        Text::Range,
        range,
        0.1,
        0.1..=10_000.0,
        Text::LightingUiSmoothInfluenceDistanceFrom,
    )
}

fn shadow_fields(ui: &mut egui::Ui, shadow: &mut SunShadow) -> bool {
    ui.checkbox(&mut shadow.enabled, Text::Shadows.plain())
        .on_hover_text(Text::LightingUiTheSunCastsShadows.plain());
    let qualities = [
        (ShadowQuality::Standard, Text::Standard),
        (ShadowQuality::High, Text::High),
    ];
    ui_kit::property_row_with_label(ui, Text::Quality.plain(), |ui, label| {
        egui::ComboBox::from_id_salt("shadow_quality")
            .width(ui.available_width())
            .truncate()
            .selected_text(match shadow.quality {
                ShadowQuality::Standard => Text::Standard.plain(),
                ShadowQuality::High => Text::High.plain(),
            })
            .show_ui(ui, |ui| {
                for (quality, label) in qualities {
                    ui.selectable_value(&mut shadow.quality, quality, label.plain());
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(Text::LightingUiHigherQualityShowsFiner.plain());
    });
    let softness = super::component_shadows::softness_field(ui, &mut shadow.softness);
    softness
        | egui::CollapsingHeader::new(Text::ComponentAdvancedShadows.plain())
            .show(ui, |ui| {
                let depth = number_field(
                    ui,
                    Text::ComponentShadowDepthBias,
                    &mut shadow.depth_bias_texels,
                    0.01,
                    0.0..=4.0,
                    Text::ComponentShadowTexels,
                );
                let normal = number_field(
                    ui,
                    Text::ComponentShadowNormalOffset,
                    &mut shadow.normal_bias_texels,
                    0.01,
                    0.0..=4.0,
                    Text::ComponentShadowTexels,
                );
                depth || normal
            })
            .body_returned
            .unwrap_or(false)
}

fn local_shadow_fields(ui: &mut egui::Ui, shadow: &mut LocalShadow) -> bool {
    let toggle = ui
        .checkbox(&mut shadow.enabled, Text::Shadows.plain())
        .on_hover_text(Text::LightingUiLocalLightCastsShadows.plain())
        .changed();
    let softness = super::component_shadows::softness_field(ui, &mut shadow.softness);
    let advanced = egui::CollapsingHeader::new(Text::ComponentAdvancedShadows.plain())
        .id_salt("local_advanced_shadows")
        .show(ui, |ui| {
            let depth = number_field(
                ui,
                Text::ComponentShadowDepthBias,
                &mut shadow.depth_bias_texels,
                0.01,
                0.0..=4.0,
                Text::ComponentShadowTexels,
            );
            let normal = number_field(
                ui,
                Text::ComponentShadowNormalOffset,
                &mut shadow.normal_bias_texels,
                0.01,
                0.0..=4.0,
                Text::ComponentShadowTexels,
            );
            depth || normal
        })
        .body_returned
        .unwrap_or(false);
    toggle || softness || advanced
}

pub(super) fn camera_priority_field(ui: &mut egui::Ui, priority: &mut i32) -> bool {
    ui_kit::property_row_with_label(ui, Text::CameraPriority.plain(), |ui, label| {
        component_field::number(ui, priority, Text::CameraPriority, 1.0, i32::MIN..=i32::MAX)
            .labelled_by(label)
            .on_hover_text(Text::CameraPriorityHint.plain())
            .changed()
    })
}

pub(super) fn transform_camera_fields(ui: &mut egui::Ui, view: &mut CameraView) -> bool {
    let CameraView::Transform(lens) = view else {
        unreachable!()
    };
    let original_ortho = matches!(lens, TransformLens::Orthographic(_));
    let mut orthographic = original_ortho;
    ui_kit::property_row_with_label(ui, Text::CameraProjection.plain(), |ui, label| {
        let mode = |ortho| {
            if ortho {
                Text::Orthographic.plain()
            } else {
                Text::Perspective.plain()
            }
        };
        let focus = super::combo_focus::ComboFocus::capture(ui, "camera_projection");
        let mut selected = false;
        let response = egui::ComboBox::from_id_salt("camera_projection")
            .width(ui.available_width())
            .selected_text(mode(orthographic))
            .show_ui(ui, |ui| {
                for option in [false, true] {
                    if ui
                        .selectable_label(orthographic == option, mode(option))
                        .clicked()
                    {
                        orthographic = option;
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    if orthographic != original_ortho {
        let look_at = lens.look_at().cloned();
        *view = match lens {
            TransformLens::Perspective(lens) => {
                CameraView::Transform(TransformLens::Orthographic(TransformOrthographic::new(
                    8.0,
                    lens.aspect_ratio,
                    OrthographicClip {
                        near: lens.clip.map_or(0.1, |plane| plane.near),
                        far: lens.clip.and_then(|plane| plane.far).unwrap_or_else(|| {
                            if lens.clip.is_some_and(|plane| plane.near >= 1000.) {
                                f32::MAX
                            } else {
                                1000.
                            }
                        }),
                    },
                )))
            }
            TransformLens::Orthographic(lens) => CameraView::transform_perspective_with_lens(
                45.,
                lens.aspect_ratio,
                Some(CameraClip {
                    near: lens.clip.near,
                    far: Some(lens.clip.far),
                }),
            ),
        };
        if let CameraView::Transform(lens) = view {
            *lens.look_at_mut() = look_at;
        }
    }
    let CameraView::Transform(lens) = view else {
        unreachable!()
    };
    match lens {
        TransformLens::Perspective(lens) => {
            let submit = number_field(
                ui,
                Text::CameraVerticalFov,
                &mut lens.vertical_fov_degrees,
                0.25,
                10.0..=120.0,
                Text::CameraTransformFovHint,
            );
            ui_kit::property_row(ui, Text::CameraAspectRatio.plain(), |ui| {
                if let Some(ratio) = lens.aspect_ratio {
                    ui.label(egui::emath::format_with_decimals_in_range(
                        f64::from(ratio),
                        0..=3,
                    ))
                    .on_hover_text(ratio.to_string());
                } else {
                    ui.label(Text::CameraViewportAdaptive.plain());
                }
            });
            let clip = lens.clip.unwrap_or(CameraClip {
                near: 0.1,
                far: Some(1000.),
            });
            ui_kit::property_row(ui, Text::CameraNearClip.plain(), |ui| {
                ui.label(format!("{}", clip.near));
            });
            ui_kit::property_row(ui, Text::CameraFarClip.plain(), |ui| {
                if let Some(far) = clip.far {
                    ui.label(format!("{far}"));
                } else {
                    ui.label(Text::CameraInfinity.plain());
                }
            });
            submit
        }
        TransformLens::Orthographic(lens) => {
            let mut submit = number_field(
                ui,
                Text::CameraVerticalSize,
                &mut lens.vertical_size,
                0.1,
                0.01..=10_000.,
                Text::CameraVerticalSizeHint,
            );
            ui_kit::property_row_with_label(ui, Text::CameraFixedAspect.plain(), |ui, label| {
                let mut fixed = lens.aspect_ratio.is_some();
                if ui
                    .checkbox(&mut fixed, "")
                    .labelled_by(label)
                    .on_hover_text(Text::CameraFixedAspectHint.plain())
                    .changed()
                {
                    lens.aspect_ratio = fixed.then_some(16. / 9.);
                }
            });
            if let Some(aspect) = &mut lens.aspect_ratio {
                submit |= number_field(
                    ui,
                    Text::CameraAspectRatio,
                    aspect,
                    0.01,
                    0.01..=100.,
                    Text::CameraFixedAspectHint,
                );
            }
            submit |= number_field(
                ui,
                Text::CameraNearClip,
                &mut lens.clip.near,
                0.01,
                f32::MIN_POSITIVE..=f32::MAX,
                Text::CameraClipHint,
            );
            submit |= number_field(
                ui,
                Text::CameraFarClip,
                &mut lens.clip.far,
                0.1,
                f32::MIN_POSITIVE..=f32::MAX,
                Text::CameraClipHint,
            );
            submit
        }
    }
}

fn number_field(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut f32,
    speed: f64,
    range: RangeInclusive<f32>,
    tooltip: Text,
) -> bool {
    let before = *value;
    ui_kit::property_row_with_label(ui, label.plain(), |ui, field_label| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(field_label)
            .on_hover_text(tooltip.plain());
    });
    before != *value
}

#[allow(clippy::too_many_arguments)]
pub(super) fn rigid_body_fields(
    ui: &mut egui::Ui,
    body_type: &mut RigidBodyType,
    mass: &mut f32,
    linear_damping: &mut f32,
    angular_damping: &mut f32,
    gravity_scale: &mut f32,
    lock_translation: &mut [bool; 3],
    lock_rotation: &mut [bool; 3],
    ccd: &mut bool,
) -> bool {
    let mut submit = false;
    ui_kit::property_row_with_label(ui, Text::ComponentBodyType.plain(), |ui, label| {
        let focus = super::combo_focus::ComboFocus::capture(ui, "rigid_body_type");
        let mut selected = false;
        let response = egui::ComboBox::from_id_salt("rigid_body_type")
            .width(ui.available_width())
            .truncate()
            .selected_text(rigid_body_type_label(*body_type).plain())
            .show_ui(ui, |ui| {
                for option in [
                    RigidBodyType::Dynamic,
                    RigidBodyType::Kinematic,
                    RigidBodyType::Static,
                ] {
                    if ui
                        .selectable_label(
                            *body_type == option,
                            rigid_body_type_label(option).plain(),
                        )
                        .clicked()
                    {
                        *body_type = option;
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    if *body_type == RigidBodyType::Dynamic {
        submit |= number_field(
            ui,
            Text::ComponentMass,
            mass,
            0.05,
            0.001..=1_000_000.0,
            Text::ComponentMass,
        );
        submit |= number_field(
            ui,
            Text::ComponentLinearDamping,
            linear_damping,
            0.01,
            0.0..=1_000.0,
            Text::ComponentLinearDamping,
        );
        submit |= number_field(
            ui,
            Text::ComponentAngularDamping,
            angular_damping,
            0.01,
            0.0..=1_000.0,
            Text::ComponentAngularDamping,
        );
        submit |= number_field(
            ui,
            Text::ComponentGravityScale,
            gravity_scale,
            0.05,
            -100.0..=100.0,
            Text::ComponentGravityScale,
        );
        axis_lock_row(ui, Text::ComponentFreezePosition, lock_translation);
        axis_lock_row(ui, Text::ComponentFreezeRotation, lock_rotation);
        if ui.button(Text::ComponentConstrainTo2d.plain()).clicked() {
            lock_translation[2] = true;
            lock_rotation[0] = true;
            lock_rotation[1] = true;
            submit = true;
        }
    }
    if *body_type != RigidBodyType::Static {
        let label = Text::ComponentContinuousCollision.plain();
        ui.checkbox(ccd, label).on_hover_text(label);
    }
    submit
}

pub(super) fn rigid_body_type_label(body_type: RigidBodyType) -> Text {
    match body_type {
        RigidBodyType::Dynamic => Text::ComponentBodyDynamic,
        RigidBodyType::Kinematic => Text::ComponentBodyKinematic,
        RigidBodyType::Static => Text::ComponentBodyStatic,
    }
}

fn joint_kind_label(kind: JointKind) -> Text {
    match kind {
        JointKind::Fixed => Text::ComponentJointFixed,
        JointKind::Hinge => Text::ComponentJointHinge,
        JointKind::Slider => Text::ComponentJointSlider,
        JointKind::Ball => Text::ComponentJointBall,
        JointKind::Spring => Text::ComponentJointSpring,
    }
}

/// A checkbox whose accessible name is its row's visible label, so a Tab
/// walk or a screen reader names it.
fn named_checkbox(
    ui: &mut egui::Ui,
    value: &mut bool,
    row: egui::Id,
    name: Text,
) -> egui::Response {
    let response = ui.checkbox(value, "").labelled_by(row);
    let (enabled, selected) = (response.enabled(), *value);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, selected, name.plain())
    });
    response
}

#[allow(clippy::too_many_arguments)]
pub(super) fn joint_fields(
    ui: &mut egui::Ui,
    owner_id: &str,
    component_id: &str,
    scene_objects: &[ObjectNode],
    kind: &mut JointKind,
    connected_body: &mut Option<String>,
    anchor: &mut [f32; 3],
    connected_anchor: &mut [f32; 3],
    axis: &mut [f32; 3],
    limits: &mut Option<[f32; 2]>,
    rest_length: &mut f32,
    stiffness: &mut f32,
    damping: &mut f32,
    collide_connected: &mut bool,
    motor: &mut Option<rot_scene::component_scene::JointMotor>,
) -> bool {
    let mut submit = false;
    ui_kit::property_row_with_label(ui, Text::ComponentJointType.plain(), |ui, label| {
        let salt = format!("joint_kind_{component_id}");
        let focus = super::combo_focus::ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(joint_kind_label(*kind).plain())
            .show_ui(ui, |ui| {
                for option in [
                    JointKind::Fixed,
                    JointKind::Hinge,
                    JointKind::Slider,
                    JointKind::Ball,
                    JointKind::Spring,
                ] {
                    if ui
                        .selectable_label(*kind == option, joint_kind_label(option).plain())
                        .clicked()
                    {
                        *kind = option;
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    ui_kit::property_row_with_label(ui, Text::ComponentConnectedBody.plain(), |ui, label| {
        let salt = format!("joint_connected_body_{component_id}");
        let focus = super::combo_focus::ComboFocus::capture(ui, &salt);
        let mut selected = false;
        let selected_label = connected_body
            .as_deref()
            .and_then(|id| scene_objects.iter().find(|obj| obj.id == id))
            .map(|obj| obj.name.as_str())
            .or(connected_body.as_deref())
            .unwrap_or(Text::ComponentWorldAnchor.plain());
        let response = egui::ComboBox::from_id_salt(&salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(selected_label)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(connected_body.is_none(), Text::ComponentWorldAnchor.plain())
                    .clicked()
                {
                    *connected_body = None;
                    selected = true;
                    ui.close();
                }
                for obj in scene_objects {
                    if obj.id == owner_id {
                        continue;
                    }
                    let is_selected = connected_body.as_deref() == Some(obj.id.as_str());
                    if ui.selectable_label(is_selected, &obj.name).clicked() {
                        *connected_body = Some(obj.id.clone());
                        selected = true;
                        ui.close();
                    }
                }
            });
        focus.restore(ui, &response.response, selected);
        response.response.labelled_by(label);
    });
    submit |= vector(
        ui,
        Text::ComponentAnchor,
        anchor,
        0.05,
        -10_000.0..=10_000.0,
    )
    .submit;
    submit |= vector(
        ui,
        Text::ComponentConnectedAnchor,
        connected_anchor,
        0.05,
        -10_000.0..=10_000.0,
    )
    .submit;
    if matches!(kind, JointKind::Hinge | JointKind::Slider) {
        submit |= vector(ui, Text::ComponentAxis, axis, 0.05, -100.0..=100.0).submit;
    }
    if matches!(kind, JointKind::Hinge | JointKind::Slider | JointKind::Ball) {
        let mut has_limits = limits.is_some();
        ui_kit::property_row_with_label(ui, Text::ComponentUseLimits.plain(), |ui, label| {
            if named_checkbox(ui, &mut has_limits, label, Text::ComponentUseLimits).changed() {
                *limits = if has_limits { Some([-1.5, 1.5]) } else { None };
            }
        });
        if let Some([min, max]) = limits {
            let max_limit = *max;
            submit |= number_field(
                ui,
                Text::ComponentMinLimit,
                min,
                0.05,
                -10_000.0..=max_limit,
                Text::ComponentMinLimit,
            );
            let min_limit = *min;
            submit |= number_field(
                ui,
                Text::ComponentMaxLimit,
                max,
                0.05,
                min_limit..=10_000.0,
                Text::ComponentMaxLimit,
            );
        }
    }
    if matches!(kind, JointKind::Spring) {
        submit |= number_field(
            ui,
            Text::ComponentRestLength,
            rest_length,
            0.05,
            0.0..=10_000.0,
            Text::ComponentRestLength,
        );
        submit |= number_field(
            ui,
            Text::ComponentStiffness,
            stiffness,
            1.0,
            0.0..=1_000_000.0,
            Text::ComponentStiffness,
        );
        submit |= number_field(
            ui,
            Text::ComponentDamping,
            damping,
            0.1,
            0.0..=1_000_000.0,
            Text::ComponentDamping,
        );
    }
    ui_kit::property_row_with_label(ui, Text::ComponentCollideConnected.plain(), |ui, label| {
        named_checkbox(
            ui,
            collide_connected,
            label,
            Text::ComponentCollideConnected,
        );
    });
    // Only a hinge or a slider has an axis to drive.
    if matches!(kind, JointKind::Hinge | JointKind::Slider) {
        let mut powered = motor.is_some();
        ui_kit::property_row_with_label(ui, Text::JointMotor.plain(), |ui, label| {
            named_checkbox(ui, &mut powered, label, Text::JointMotor);
        });
        if powered != motor.is_some() {
            *motor = powered.then(Default::default);
            submit = true;
        }
        if let Some(motor) = motor {
            use rot_scene::component_scene::JointMotor;
            ui_kit::property_row_with_label(ui, Text::JointMotorVelocity.plain(), |ui, id| {
                component_field::number(
                    ui,
                    &mut motor.target_velocity,
                    Text::JointMotorVelocity,
                    0.05,
                    -JointMotor::MAX_VELOCITY..=JointMotor::MAX_VELOCITY,
                )
                .labelled_by(id);
            });
            ui_kit::property_row_with_label(ui, Text::JointMotorMaxForce.plain(), |ui, id| {
                component_field::number(
                    ui,
                    &mut motor.max_force,
                    Text::JointMotorMaxForce,
                    1.0,
                    0.0..=JointMotor::MAX_FORCE,
                )
                .labelled_by(id);
            });
        }
    } else if motor.is_some() {
        // A motor cannot stay on a kind that has no axis.
        *motor = None;
        submit = true;
    }
    submit
}

#[allow(clippy::too_many_arguments)]
pub(super) fn character_controller_fields(
    ui: &mut egui::Ui,
    radius: &mut f32,
    height: &mut f32,
    offset: &mut [f32; 3],
    slope_limit_degrees: &mut f32,
    step_height: &mut f32,
    skin_width: &mut f32,
    snap_to_ground: &mut f32,
) -> bool {
    let mut submit = false;
    submit |= number_field(
        ui,
        Text::ComponentRadius,
        radius,
        0.01,
        0.05..=100.0,
        Text::ComponentRadius,
    );
    let min_height = (*radius * 2.0).max(0.1);
    if *height < min_height {
        *height = min_height;
    }
    submit |= number_field(
        ui,
        Text::ComponentHeight,
        height,
        0.02,
        min_height..=200.0,
        Text::ComponentHeight,
    );
    submit |= vector(
        ui,
        Text::ComponentOffset,
        offset,
        0.05,
        -10_000.0..=10_000.0,
    )
    .submit;
    submit |= number_field(
        ui,
        Text::ComponentSlopeLimit,
        slope_limit_degrees,
        0.5,
        0.0..=89.0,
        Text::ComponentSlopeLimit,
    );
    submit |= number_field(
        ui,
        Text::ComponentStepHeight,
        step_height,
        0.01,
        0.0..=10.0,
        Text::ComponentStepHeight,
    );
    submit |= number_field(
        ui,
        Text::ComponentSkinWidth,
        skin_width,
        0.002,
        0.001..=1.0,
        Text::ComponentSkinWidth,
    );
    submit |= number_field(
        ui,
        Text::ComponentSnapToGround,
        snap_to_ground,
        0.01,
        0.0..=10.0,
        Text::ComponentSnapToGround,
    );
    submit
}

fn axis_lock_row(ui: &mut egui::Ui, label: Text, flags: &mut [bool; 3]) {
    ui_kit::property_row(ui, label.plain(), |ui| {
        ui.horizontal(|ui| {
            for (axis, flag) in flags.iter_mut().enumerate() {
                let axis_label = [
                    Text::ComponentAxisX,
                    Text::ComponentAxisY,
                    Text::ComponentAxisZ,
                ][axis]
                    .plain();
                ui.checkbox(flag, axis_label);
            }
        });
    });
}

#[derive(Default)]
pub(super) struct ComponentPicker {
    search: String,
    open: bool,
    picking_script: bool,
    /// Component > Create Ragdoll was chosen.
    ragdoll: bool,
}

fn script_filename(source: &str) -> &str {
    source.rsplit('/').next().unwrap_or(source)
}

impl ComponentPicker {
    /// Whether Create Ragdoll was chosen since the last call.
    pub(super) fn take_ragdoll(&mut self) -> bool {
        std::mem::take(&mut self.ragdoll)
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        owner: &ObjectNode,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Option<AddComponent> {
        self.show_with_label(ui, Text::ComponentAdd, owner, assets)
    }

    pub(super) fn show_with_label(
        &mut self,
        ui: &mut egui::Ui,
        label: Text,
        owner: &ObjectNode,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Option<AddComponent> {
        let mut add = None;
        let mut enter_script_picker = false;
        let contents = |ui: &mut egui::Ui| {
            if self.picking_script {
                ui.label(Text::ChooseScript.plain());
            }
            let edit = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(
                if self.picking_script {
                    Text::ComponentSearchScripts.plain()
                } else {
                    Text::ComponentSearch.plain()
                },
            ));
            if !self.open {
                edit.request_focus();
            }
            let submit = (edit.has_focus() || edit.lost_focus())
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            let search = self.search.trim().to_ascii_lowercase();
            if self.picking_script {
                let scripts: Vec<_> = assets
                    .into_iter()
                    .flat_map(rot_assets::AssetStore::infos)
                    .filter(|info| {
                        info.kind == rot_assets::AssetKind::Script
                            && info.status == rot_assets::AssetStatus::Ready
                    })
                    .collect();
                let mut names = BTreeMap::new();
                for info in &scripts {
                    *names.entry(script_filename(&info.source)).or_insert(0usize) += 1;
                }
                let mut found = false;
                egui::ScrollArea::vertical()
                    .max_height(240.)
                    .show(ui, |ui| {
                        for info in scripts
                            .into_iter()
                            .filter(|info| info.source.to_ascii_lowercase().contains(&search))
                        {
                            found = true;
                            let basename = script_filename(&info.source);
                            let label = if names[basename] > 1 {
                                info.source.as_str()
                            } else {
                                basename
                            };
                            let chosen = ui
                                .add(egui::Button::new(label).truncate())
                                .on_hover_text(&info.source)
                                .clicked();
                            if chosen || (submit && add.is_none()) {
                                add = Some(AddComponent::Script {
                                    source: info.id.clone(),
                                    owner: owner.id.clone(),
                                });
                                ui.close();
                                break;
                            }
                        }
                    });
                if !found {
                    ui.label(Text::ComponentNoScriptFiles.plain());
                }
                return;
            }
            let has_rigid_body = owner
                .components
                .iter()
                .any(|component| matches!(component.kind, Component::RigidBody { .. }));
            let has_cc = owner
                .components
                .iter()
                .any(|component| matches!(component.kind, Component::CharacterController { .. }));
            for kind in [
                AddComponent::MeshRenderer,
                AddComponent::Foliage,
                AddComponent::AudioSource,
                AddComponent::AudioListener,
                AddComponent::AudioReverbZone,
                AddComponent::PostProcessVolume,
                AddComponent::ParticleSystem,
                AddComponent::SpriteRenderer,
                AddComponent::Tilemap,
                AddComponent::Water,
                AddComponent::Decal,
                AddComponent::LineRenderer,
                AddComponent::TrailRenderer,
                AddComponent::TwoBoneIk,
                AddComponent::Vehicle,
                AddComponent::UiButton,
                AddComponent::UiSlider,
                AddComponent::UiToggle,
                AddComponent::UiInputField,
                AddComponent::UiLayout,
                AddComponent::UiDropdown,
                AddComponent::Collider,
                AddComponent::RigidBody,
                AddComponent::Joint,
                AddComponent::CharacterController,
                AddComponent::NavAgent,
                AddComponent::NavLink,
                AddComponent::NavArea,
                AddComponent::NavObstacle,
                AddComponent::AiController,
                AddComponent::BehaviorTree,
                AddComponent::NetSync,
                AddComponent::Timeline,
                AddComponent::AnimationPlayer,
                AddComponent::Camera,
                AddComponent::Light,
                AddComponent::DirectionalLight,
                AddComponent::SpotLight,
                AddComponent::ReflectionProbe,
                AddComponent::LightProbe,
                AddComponent::KeepAcrossScenes,
            ] {
                // A Button, a Slider, a Toggle or an Input Field needs a Rect
                // Transform and excludes the others.
                if matches!(
                    kind,
                    AddComponent::UiButton
                        | AddComponent::UiSlider
                        | AddComponent::UiToggle
                        | AddComponent::UiInputField
                        | AddComponent::UiDropdown
                ) && (!owner
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::UiRect(_)))
                    || owner.components.iter().any(|component| {
                        matches!(
                            component.kind,
                            Component::UiButton(_)
                                | Component::UiSlider(_)
                                | Component::UiToggle(_)
                                | Component::UiInputField(_)
                                | Component::UiDropdown(_)
                        )
                    }))
                {
                    continue;
                }
                if matches!(kind, AddComponent::Foliage)
                    && owner
                        .components
                        .iter()
                        .any(|part| matches!(part.kind, Component::Foliage(_)))
                {
                    continue;
                }
                if matches!(kind, AddComponent::RigidBody) && (has_rigid_body || has_cc) {
                    continue;
                }
                // One Nav Agent per object, and not beside a Character
                // Controller or a Navigation Obstacle.
                if matches!(kind, AddComponent::NavAgent)
                    && (has_cc
                        || owner.components.iter().any(|component| {
                            matches!(
                                component.kind,
                                Component::NavAgent(_) | Component::NavObstacle(_)
                            )
                        }))
                {
                    continue;
                }
                // An obstacle is never on a Nav Agent's object.
                if matches!(kind, AddComponent::NavObstacle)
                    && owner
                        .components
                        .iter()
                        .any(|component| matches!(component.kind, Component::NavAgent(_)))
                {
                    continue;
                }
                if matches!(
                    kind,
                    AddComponent::AiController | AddComponent::BehaviorTree
                ) && (has_cc
                    || owner.components.iter().any(|part| {
                        matches!(
                            part.kind,
                            Component::AiController(_)
                                | Component::BehaviorTree(_)
                                | Component::RigidBody {
                                    body_type: RigidBodyType::Dynamic,
                                    ..
                                }
                        )
                    }))
                {
                    continue;
                }
                if matches!(kind, AddComponent::CharacterController) && (has_cc || has_rigid_body) {
                    continue;
                }
                // One Two Bone IK per end bone, which needs bones above it.
                if matches!(kind, AddComponent::TwoBoneIk)
                    && (owner.parent.is_none()
                        || owner
                            .components
                            .iter()
                            .any(|part| matches!(part.kind, Component::TwoBoneIk(_))))
                {
                    continue;
                }
                // One Vehicle per car, beside its Dynamic Rigid Body.
                if matches!(kind, AddComponent::Vehicle)
                    && owner
                        .components
                        .iter()
                        .fold((true, false), |(none, dynamic), part| {
                            (
                                none && !matches!(part.kind, Component::Vehicle(_)),
                                dynamic
                                    || matches!(
                                        part.kind,
                                        Component::RigidBody {
                                            body_type: RigidBodyType::Dynamic,
                                            ..
                                        }
                                    ),
                            )
                        })
                        != (true, true)
                {
                    continue;
                }
                if !super::component_workspace::component_water::can_add(&kind, owner)
                    || !super::component_workspace::component_decal::can_add(&kind, owner)
                {
                    continue;
                }
                if matches!(kind, AddComponent::NetSync)
                    && !crate::scene_editor::component_workspace::component_net_sync::can_add(owner)
                {
                    continue;
                }
                if kind.label().plain().to_ascii_lowercase().contains(&search)
                    && (ui.button(kind.label().plain()).clicked() || submit && add.is_none())
                {
                    add = Some(kind);
                    ui.close();
                }
            }
            if Text::ComponentScript
                .plain()
                .to_ascii_lowercase()
                .contains(&search)
                && (ui.button(Text::ComponentScript.plain()).clicked() || submit && add.is_none())
            {
                enter_script_picker = true;
            }
            // Component > Create Ragdoll, on an Animator's object.
            if label == Text::ComponentMenu
                && owner
                    .components
                    .iter()
                    .any(|part| matches!(part.kind, Component::Animator { .. }))
                && Text::LabelCreateRagdoll
                    .plain()
                    .to_ascii_lowercase()
                    .contains(&search)
            {
                ui.separator();
                if ui.button(Text::LabelCreateRagdoll.plain()).clicked()
                    || submit && add.is_none() && !enter_script_picker
                {
                    self.ragdoll = true;
                    ui.close();
                }
            }
        };
        // Script opens a second page in the same menu. Only a final choice
        // closes it from inside, so the search field also stays usable.
        let config = egui::menu::MenuConfig::find(ui)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (_, popup) = if egui::menu::is_in_menu(ui) {
            egui::menu::SubMenuButton::new(label.plain())
                .config(config)
                .ui(ui, contents)
        } else {
            egui::menu::MenuButton::new(label.plain())
                .config(config)
                .ui(ui, contents)
        };
        let visible = popup.is_some() && add.is_none() && !self.ragdoll;
        self.open = visible && !enter_script_picker;
        if !self.open {
            self.search.clear();
        }
        if enter_script_picker || !visible {
            self.picking_script = enter_script_picker;
        }
        add
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A screen reader or a Tab walk reads each joint checkbox by its row
    /// label, as it reads the number fields beside them (P5B-125).
    #[test]
    fn joint_checkboxes_carry_their_row_labels_as_names() {
        let ctx = egui::Context::default();
        crate::editor_theme::configure(&ctx);
        ctx.enable_accesskit();
        let mut kind = JointKind::Hinge;
        let mut connected_body = None;
        let (mut anchor, mut connected_anchor, mut axis) = ([0.0; 3], [0.0; 3], [0.0, 1.0, 0.0]);
        let mut limits = Some([-1.0, 1.0]);
        let (mut rest_length, mut stiffness, mut damping) = (1.0, 10.0, 1.0);
        let mut collide_connected = false;
        let mut motor = Some(rot_scene::component_scene::JointMotor::default());
        let mut output = ctx.run_ui(
            egui::RawInput {
                focused: true,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(480., 1200.),
                )),
                ..Default::default()
            },
            |ui| {
                joint_fields(
                    ui,
                    "door",
                    "door-hinge",
                    &[],
                    &mut kind,
                    &mut connected_body,
                    &mut anchor,
                    &mut connected_anchor,
                    &mut axis,
                    &mut limits,
                    &mut rest_length,
                    &mut stiffness,
                    &mut damping,
                    &mut collide_connected,
                    &mut motor,
                );
            },
        );
        output.textures_delta.clear();
        let tree = output.platform_output.accesskit_update.unwrap();
        let mut names: Vec<_> = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == egui::accesskit::Role::CheckBox)
            .map(|(_, node)| node.label().unwrap_or_default().to_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                Text::ComponentCollideConnected.plain(),
                Text::JointMotor.plain(),
                Text::ComponentUseLimits.plain(),
            ]
        );
    }

    #[test]
    fn pointer_script_choice_keeps_picker_open_until_attach_or_dismiss() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/tmp");
        std::fs::create_dir_all(&root).unwrap();
        let project = tempfile::tempdir_in(root).unwrap();
        std::fs::create_dir(project.path().join("Assets")).unwrap();
        std::fs::write(project.path().join("Assets/Walk.lua"), "return {}").unwrap();
        let mut assets = rot_assets::AssetStore::open(project.path()).unwrap();
        assets.import("walk", "Assets/Walk.lua").unwrap();
        let owner = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "player".into(),
            name: "Player".into(),
            enabled: true,
            parent: None,
            transform: Default::default(),
            components: Vec::new(),
        };
        let ctx = egui::Context::default();
        let mut picker = ComponentPicker::default();
        let mut frame = |events| {
            let mut added = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1200., 1440.),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    added = picker.show(ui, &owner, Some(&assets)).or(added.take());
                },
            );
            output.textures_delta.clear();
            (added, output.shapes)
        };
        let find = |shapes: &[egui::epaint::ClippedShape], label: &str| {
            shapes.iter().find_map(|shape| match &shape.shape {
                egui::epaint::Shape::Text(text) if text.galley.job.text == label => {
                    Some(text.pos + text.galley.size() / 2.)
                }
                _ => None,
            })
        };
        let click = |pos| {
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(pos), button(true), button(false)]
        };
        let choose = Text::ChooseScript.plain();
        let add = Text::ComponentAdd.plain();
        let script = Text::ComponentScript.plain();
        // Do not assume a click on Script dismissed the menu. Draw its next
        // page and then try the three ordinary ways of leaving it.
        for exit in ["escape", "outside", "attach"] {
            let (_, shapes) = frame(vec![]);
            let button = find(&shapes, add).unwrap();
            frame(click(button));
            let (_, shapes) = frame(vec![]);
            let script_button = find(&shapes, script).unwrap();
            frame(click(script_button));
            let (_, shapes) = frame(vec![]);
            assert!(
                find(&shapes, choose).is_some(),
                "Script chooser was dismissed"
            );
            let choice = match exit {
                "escape" => vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                "outside" => click(egui::pos2(1100., 1100.)),
                _ => click(find(&shapes, "Walk.lua").unwrap()),
            };
            let (added, _) = frame(choice);
            if exit == "attach" {
                assert!(matches!(added, Some(AddComponent::Script { source, owner })
                    if source == "walk" && owner == "player"));
            } else {
                assert!(added.is_none());
            }
            let (_, shapes) = frame(vec![]);
            assert!(
                find(&shapes, choose).is_none(),
                "{exit} left the chooser open"
            );
        }
    }

    #[test]
    fn skin_joint_list_scrolls_as_one_keyboard_stop_only_when_it_overflows() {
        use egui::Key;

        let joints: Vec<_> = (0..58).map(|slot| format!("Joint {slot}")).collect();
        for count in [0, 1, joints.len()] {
            let ctx = egui::Context::default();
            crate::editor_theme::configure(&ctx);
            let mut next = egui::Id::NULL;
            let mut list_id = egui::Id::NULL;
            let mut time = 0.0;
            let mut frame = |key: Option<Key>| {
                time += 0.125;
                let events = key
                    .into_iter()
                    .flat_map(|key| {
                        [true, false].map(|pressed| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed,
                            repeat: false,
                            modifiers: egui::Modifiers::NONE,
                        })
                    })
                    .collect();
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        focused: true,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(320.0, 280.0),
                        )),
                        time: Some(time),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        list_id = ui.make_persistent_id("skin_joints_keyboard");
                        skin_fields(ui, &joints[..count], &[]);
                        next = ui.button("Next").id;
                    },
                );
                output.textures_delta.clear();
                (next, list_id, output.shapes)
            };
            let visible = |shapes: &[egui::epaint::ClippedShape], label| {
                shapes.iter().any(|shape| {
                    matches!(
                        &shape.shape,
                        egui::Shape::Text(text)
                            if text.galley.job.text == label
                                && shape.clip_rect.contains_rect(text.visual_bounding_rect())
                    )
                })
            };
            frame(None);
            let (next, list_id, top) = frame(Some(Key::Tab));
            assert_eq!(visible(&top, "Joint 0"), count > 0);
            assert!(!visible(&top, "Joint 57"));
            if count < 2 {
                assert_eq!(ctx.memory(|memory| memory.focused()), Some(next));
                assert!(ctx.read_response(next).unwrap().rect.top() < 80.0);
                continue;
            }
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(list_id));
            frame(Some(Key::End));
            let (_, _, bottom) = frame(None);
            assert!(
                visible(&bottom, "Joint 57"),
                "painted joint rows: {:?}",
                bottom
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) => Some((
                            text.galley.job.text.as_str(),
                            text.visual_bounding_rect(),
                            shape.clip_rect,
                        )),
                        _ => None,
                    })
                    .collect::<Vec<_>>()
            );
            assert!(visible(&bottom, "57:"));
            assert!(!visible(&bottom, "Joint 0"));
            frame(Some(Key::Home));
            let (_, _, top) = frame(None);
            assert!(visible(&top, "Joint 0"));
            frame(Some(Key::Tab));
            assert_eq!(ctx.memory(|memory| memory.focused()), Some(next));
        }
    }

    #[test]
    fn tabbing_transform_and_lens_keeps_the_authored_floats() {
        let ctx = egui::Context::default();
        let mut draft = ObjectNode {
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            id: "camera".into(),
            name: "Camera".into(),
            parent: None,
            enabled: true,
            transform: rot_scene::Transform {
                translation: [0.123456, 2.34567, -0.456789],
                rotation: [0.02, 0.73, -0.04],
                scale: [1.234567, 2.345678, 1.054321],
            },
            components: Vec::new(),
        };
        let original = draft.transform.clone();
        let mut fov = 45.12345;
        for index in 0..=11 {
            let events = if index == 0 {
                Vec::new()
            } else {
                [true, false]
                    .map(|pressed| egui::Event::Key {
                        key: egui::Key::Tab,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .to_vec()
            };
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    assert_eq!(transform(ui, &mut draft), TransformEdit::default());
                    assert!(!number_field(
                        ui,
                        Text::CameraVerticalFov,
                        &mut fov,
                        0.25,
                        10.0..=120.0,
                        Text::CameraTransformFovHint
                    ));
                    let _ = ui.button(Text::CameraMakeActive.plain());
                },
            );
            output.textures_delta.clear();
            assert_eq!(draft.transform, original);
            assert_eq!(fov, 45.12345);
        }
    }

    #[test]
    fn directional_light_advanced_shadows_commit_on_enter() {
        let ctx = egui::Context::default();
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let mut shadow = SunShadow {
            enabled: true,
            quality: ShadowQuality::High,
            ..SunShadow::default()
        };
        let mut submissions = 0;
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| submissions += usize::from(shadow_fields(ui, &mut shadow)),
            );
            output.textures_delta.clear();
        };
        let key = |key| {
            [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
        };
        frame(vec![]);
        frame(key(egui::Key::Tab).into()); // Shadows
        frame(key(egui::Key::Tab).into()); // Quality
        frame(key(egui::Key::Tab).into()); // Softness
        frame(key(egui::Key::Tab).into()); // Advanced Shadows
        frame(key(egui::Key::Enter).into());
        frame(vec![]);
        frame(key(egui::Key::Tab).into()); // Depth Bias
        frame(vec![egui::Event::Text("1.25".into())]);
        frame(key(egui::Key::Tab).into()); // Normal Offset
        frame(vec![egui::Event::Text("2.5".into())]);
        frame(key(egui::Key::Enter).into());
        frame(vec![]);
        assert_eq!(submissions, 2);
        assert_eq!(
            shadow,
            SunShadow {
                enabled: true,
                quality: ShadowQuality::High,
                depth_bias_texels: 1.25,
                normal_bias_texels: 2.5,
                softness: 0.0,
            }
        );
    }

    #[test]
    fn point_light_fields_tab_and_submit_numeric_changes() {
        let ctx = egui::Context::default();
        let original = [0.13, 0.24, 0.35];
        let mut color = original;
        let mut intensity = 1.0;
        let mut kind = LightKind::Point {
            range: 5.0,
            shadow: LocalShadow::default(),
        };
        let mut submissions = 0;
        let mut frame = |events| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    ..Default::default()
                },
                |ui| {
                    submissions +=
                        usize::from(light_fields(ui, &mut color, &mut intensity, &mut kind));
                },
            );
            output.textures_delta.clear();
        };
        let key = |key| {
            [true, false].map(|pressed| egui::Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
        };
        frame(vec![]);
        frame(key(egui::Key::Tab).into()); // Color
        frame(key(egui::Key::Tab).into()); // Intensity
        frame(vec![egui::Event::Text("2.5".into())]);
        frame(key(egui::Key::Tab).into()); // Range, committing Intensity on focus loss
        frame(vec![egui::Event::Text("7.5".into())]);
        frame(key(egui::Key::Enter).into());
        frame(vec![]);
        assert_eq!(submissions, 2);
        assert_eq!(intensity, 2.5);
        assert_eq!(
            kind,
            LightKind::Point {
                range: 7.5,
                shadow: LocalShadow::default(),
            }
        );
        assert_eq!(color, original);
    }

    #[test]
    fn spot_and_point_local_shadow_toggle_submits_change() {
        let ctx = egui::Context::default();
        let mut color = [1.0; 3];
        let mut intensity = 1.0;
        let mut kind = LightKind::Spot {
            range: 8.0,
            inner_degrees: 10.0,
            outer_degrees: 35.0,
            shadow: LocalShadow::default(),
        };
        let mut changed = false;
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            changed = light_fields(ui, &mut color, &mut intensity, &mut kind);
        });
        output.textures_delta.clear();
        assert!(!changed);
        if let LightKind::Spot { shadow, .. } = &mut kind {
            shadow.enabled = true;
            shadow.depth_bias_texels = 0.25;
        }
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            light_fields(ui, &mut color, &mut intensity, &mut kind);
        });
        output.textures_delta.clear();
        assert_eq!(
            kind,
            LightKind::Spot {
                range: 8.0,
                inner_degrees: 10.0,
                outer_degrees: 35.0,
                shadow: LocalShadow {
                    enabled: true,
                    depth_bias_texels: 0.25,
                    normal_bias_texels: 0.0,
                    softness: 0.0,
                },
            }
        );
    }
}
