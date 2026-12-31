//! **Open Help** on an Inspector component header: the component's heading in
//! the generated component reference, `docs/guide/components.md`.
use super::component_inspector::component_label;
use crate::strings::Text;
use rot_scene::component_scene::Component;

/// The component reference, as the Documentation window names it.
pub(super) const REFERENCE_PATH: &str = "docs/guide/components.md";

/// The catalog type of a component, as `rot_tools` `topic:components` names it.
/// Tests use it to match each Inspector header to its catalog entry.
#[cfg(test)]
pub(super) const fn type_key(component: &Component) -> &'static str {
    match component {
        Component::AiController(_) => "ai_controller",
        Component::BehaviorTree(_) => "behavior_tree",
        Component::Animator { .. } => "animator",
        Component::AudioListener => "audio_listener",
        Component::KeepAcrossScenes => "keep_across_scenes",
        Component::AudioReverbZone(_) => "audio_reverb_zone",
        Component::PostProcessVolume(_) => "post_process_volume",
        Component::CameraArea(_) => "camera_area",
        Component::ForceVolume(_) => "force_volume",
        Component::WindZone(_) => "wind_zone",
        Component::Breakable(_) => "breakable",
        Component::AnimationPlayer(_) => "animation_player",
        Component::Path(_) => "path",
        Component::PathMesh(_) => "path_mesh",
        Component::TargetGroup(_) => "target_group",
        Component::WorldPart(_) => "world_part",
        Component::AudioSource(_) => "audio_source",
        Component::Camera { .. } => "camera",
        Component::CharacterController { .. } => "character_controller",
        Component::Collider { .. } => "collider",
        Component::Decal(_) => "decal",
        Component::LensFlare(_) => "lens_flare",
        Component::Light2d(_) => "light_2d",
        Component::Foliage(_) => "foliage",
        Component::Joint { .. } => "joint",
        Component::Light { .. } => "light",
        Component::LightProbe(_) => "light_probe",
        Component::LightProbeVolume(_) => "light_probe_volume",
        Component::LineRenderer(_) => "line_renderer",
        Component::TrailRenderer(_) => "trail_renderer",
        Component::MeshRenderer { .. } => "mesh_renderer",
        Component::NavAgent(_) => "nav_agent",
        Component::NavLink(_) => "nav_link",
        Component::NavArea(_) => "nav_area",
        Component::NavObstacle(_) => "nav_obstacle",
        Component::NetSync(_) => "net_sync",
        Component::ParticleSystem(_) => "particle_system",
        Component::ReflectionProbe(_) => "reflection_probe",
        Component::RigidBody { .. } => "rigid_body",
        Component::Script { .. } => "script",
        Component::Skin { .. } => "skin",
        Component::SpriteRenderer(_) => "sprite_renderer",
        Component::Tilemap(_) => "tilemap",
        Component::Timeline(_) => "timeline",
        Component::TwoBoneIk(_) => "two_bone_ik",
        Component::LookAt(_) => "look_at",
        Component::UiButton(_) => "ui_button",
        Component::UiCanvas(_) => "ui_canvas",
        Component::UiImage(_) => "ui_image",
        Component::UiInputField(_) => "ui_input_field",
        Component::UiLayout(_) => "ui_layout",
        Component::UiRect(_) => "ui_rect",
        Component::UiSlider(_) => "ui_slider",
        Component::UiText(_) => "ui_text",
        Component::UiToggle(_) => "ui_toggle",
        Component::UiDropdown(_) => "ui_dropdown",
        Component::UiOnScreenControl(_) => "ui_on_screen_control",
        Component::Vehicle(_) => "vehicle",
        Component::Water(_) => "water",
    }
}

/// The reference heading: the Inspector's label, with one Light heading for
/// the Point, Spot and Directional headers.
pub(super) fn heading(component: &Component) -> Text {
    match component {
        Component::Light { .. } => Text::ComponentLight,
        other => component_label(other),
    }
}

/// The heading **Open Help** opens for this component.
pub(super) fn anchor(component: &Component) -> String {
    rot_support::docs::anchor(heading(component).plain())
}

#[cfg(test)]
#[path = "component_reference_tests.rs"]
pub(crate) mod reference_tests;
