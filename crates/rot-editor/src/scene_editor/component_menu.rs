use super::component_inspector::AddComponent;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{
    AnimatorStart, Component, ComponentInstance, ObjectNode, ScriptMovement,
};
use rot_scene::{BindingTarget, LightKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Reset,
    Copy,
    Paste,
    MoveUp,
    MoveDown,
    Remove,
    /// Open the component's entry in the component reference. Changes nothing.
    OpenHelp,
}

impl Action {
    pub(super) fn label(self) -> Text {
        match self {
            Self::Reset => Text::ComponentReset,
            Self::Copy => Text::ComponentCopyValues,
            Self::Paste => Text::ComponentPasteValues,
            Self::MoveUp => Text::ComponentMoveUp,
            Self::MoveDown => Text::ComponentMoveDown,
            Self::Remove => Text::Remove,
            Self::OpenHelp => Text::ComponentOpenHelp,
        }
    }
}

pub(super) fn matches(left: &Component, right: &Component) -> bool {
    std::mem::discriminant(left) == std::mem::discriminant(right)
}

pub(super) fn show(
    ui: &mut egui::Ui,
    can_paste: bool,
    can_move_up: bool,
    can_move_down: bool,
) -> Option<Action> {
    let button = ui_kit::icon_button_with_tip(
        ui,
        "",
        Text::ComponentOptions.plain(),
        Text::ComponentOptionsTip.plain(),
        false,
    );
    #[cfg(test)]
    super::component_field::remember_test_field(ui, Text::ComponentOptions, button.id);
    let color = ui.style().interact(&button).fg_stroke.color;
    for offset in [-4.0, 0.0, 4.0] {
        ui.painter()
            .circle_filled(button.rect.center() + egui::vec2(0.0, offset), 1.25, color);
    }
    egui::Popup::menu(&button)
        .show(|ui| items(ui, can_paste, can_move_up, can_move_down))
        .and_then(|response| response.inner)
}

pub(super) fn items(
    ui: &mut egui::Ui,
    can_paste: bool,
    can_move_up: bool,
    can_move_down: bool,
) -> Option<Action> {
    let mut chosen = None;
    for (action, enabled) in [
        (Action::Reset, true),
        (Action::Copy, true),
        (Action::Paste, can_paste),
        (Action::MoveUp, can_move_up),
        (Action::MoveDown, can_move_down),
        (Action::Remove, true),
    ] {
        if ui
            .add_enabled(enabled, egui::Button::new(action.label().plain()))
            .clicked()
        {
            chosen = Some(action);
            ui.close();
        }
    }
    ui.separator();
    if ui.button(Action::OpenHelp.label().plain()).clicked() {
        chosen = Some(Action::OpenHelp);
        ui.close();
    }
    chosen
}

pub(super) fn apply(
    action: Action,
    object: &mut ObjectNode,
    index: usize,
    clipboard: &mut Option<ComponentInstance>,
) {
    let count = object.components.len();
    let Some(item) = object.components.get_mut(index) else {
        return;
    };
    match action {
        Action::Copy => *clipboard = Some(item.clone()),
        Action::Paste => {
            if let Some(source) = clipboard
                .as_ref()
                .filter(|source| matches(&source.kind, &item.kind))
            {
                item.kind = source.kind.clone();
                item.enabled = source.enabled;
                if let Component::Script { binding, .. } = &mut item.kind {
                    if let BindingTarget::Object(owner) = &mut binding.target {
                        owner.clone_from(&object.id);
                    }
                }
            }
        }
        Action::Reset => reset(item),
        Action::MoveUp if index > 0 => object.components.swap(index, index - 1),
        Action::MoveDown if index + 1 < count => object.components.swap(index, index + 1),
        Action::Remove => {
            object.components.remove(index);
        }
        Action::MoveUp | Action::MoveDown | Action::OpenHelp => {}
    }
}

fn reset(item: &mut ComponentInstance) {
    item.enabled = true;
    let kind = match &mut item.kind {
        Component::AudioSource(_) => AddComponent::AudioSource,
        Component::AudioListener => AddComponent::AudioListener,
        Component::KeepAcrossScenes => AddComponent::KeepAcrossScenes,
        Component::AudioReverbZone(_) => AddComponent::AudioReverbZone,
        Component::PostProcessVolume(_) => AddComponent::PostProcessVolume,
        Component::CameraArea(_) => AddComponent::CameraArea,
        Component::ForceVolume(_) => AddComponent::ForceVolume,
        Component::WindZone(_) => AddComponent::WindZone,
        Component::Breakable(_) => AddComponent::Breakable,
        Component::AnimationPlayer(_) => AddComponent::AnimationPlayer,
        Component::Path(_) => AddComponent::Path,
        Component::PathMesh(_) => AddComponent::PathMesh,
        Component::TargetGroup(_) => AddComponent::TargetGroup,
        Component::WorldPart(_) => AddComponent::WorldPart,
        Component::ParticleSystem(_) => AddComponent::ParticleSystem,
        Component::SpriteRenderer(_) => AddComponent::SpriteRenderer,
        Component::Tilemap(_) => AddComponent::Tilemap,
        Component::Water(_) => AddComponent::Water,
        Component::Decal(_) => AddComponent::Decal,
        Component::LensFlare(_) => AddComponent::LensFlare,
        Component::Light2d(_) => AddComponent::Light2d,
        Component::LineRenderer(_) => AddComponent::LineRenderer,
        Component::TrailRenderer(_) => AddComponent::TrailRenderer,
        Component::TwoBoneIk(_) => AddComponent::TwoBoneIk,
        Component::LookAt(_) => AddComponent::LookAt,
        Component::Vehicle(_) => AddComponent::Vehicle,
        Component::UiCanvas(_) => AddComponent::UiCanvas,
        Component::UiRect(_) => AddComponent::UiRect,
        Component::UiText(_) => AddComponent::UiText,
        Component::UiImage(_) => AddComponent::UiImage,
        Component::UiButton(_) => AddComponent::UiButton,
        Component::UiSlider(_) => AddComponent::UiSlider,
        Component::UiToggle(_) => AddComponent::UiToggle,
        Component::UiInputField(_) => AddComponent::UiInputField,
        Component::UiLayout(_) => AddComponent::UiLayout,
        Component::UiDropdown(_) => AddComponent::UiDropdown,
        Component::UiOnScreenControl(_) => AddComponent::UiOnScreenControl,
        Component::NavAgent(_) => AddComponent::NavAgent,
        Component::NavLink(_) => AddComponent::NavLink,
        Component::NavArea(_) => AddComponent::NavArea,
        Component::NavObstacle(_) => AddComponent::NavObstacle,
        Component::AiController(_) => AddComponent::AiController,
        Component::BehaviorTree(_) => AddComponent::BehaviorTree,
        Component::NetSync(_) => AddComponent::NetSync,
        Component::Timeline(_) => AddComponent::Timeline,
        Component::MeshRenderer { .. } => AddComponent::MeshRenderer,
        Component::Foliage(_) => AddComponent::Foliage,
        Component::Collider { .. } => AddComponent::Collider,
        Component::RigidBody { .. } => AddComponent::RigidBody,
        Component::Joint { .. } => AddComponent::Joint,
        Component::CharacterController { .. } => AddComponent::CharacterController,
        Component::Camera { .. } => AddComponent::Camera,
        Component::ReflectionProbe(_) => AddComponent::ReflectionProbe,
        Component::LightProbe(_) => AddComponent::LightProbe,
        Component::LightProbeVolume(_) => AddComponent::LightProbeVolume,
        Component::Light { kind, .. } => match kind {
            LightKind::Point { .. } => AddComponent::Light,
            LightKind::Spot { .. } => AddComponent::SpotLight,
            LightKind::Area { .. } => AddComponent::AreaLight,
            LightKind::Directional { .. } => AddComponent::DirectionalLight,
        },
        Component::Animator {
            binding,
            start_playback,
            playback_speed,
            state_machine,
            root_motion,
        } => {
            // Imported targets and the clip are required for a usable Animator.
            binding.looping = false;
            *start_playback = AnimatorStart::default();
            *playback_speed = 1.0;
            *state_machine = None;
            *root_motion = None;
            return;
        }
        Component::Script {
            binding, movement, ..
        } => {
            binding.enabled = true;
            binding.properties.clear();
            binding.state_defaults.clear();
            binding.commands.clear();
            *movement = ScriptMovement::default();
            return;
        }
        // The imported joint references and inverse bind matrices define this skin.
        Component::Skin { .. } => return,
    };
    item.kind = kind.instance(String::new()).kind;
}
