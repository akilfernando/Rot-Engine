//! Add Component and Choose Script share one popup and one search field.
use super::{script_filename, AddComponent, Component, ObjectNode, RigidBodyType, Text};
use crate::{
    scene_editor::{component_workspace, mark_choice, mark_for_tutorial, mark_script},
    ui_kit,
    workspace::Action,
};
use eframe::egui;
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::scene_editor) struct ComponentPicker {
    search: String,
    open: bool,
    picking_script: bool,
    scroll_id: Option<egui::Id>,
    /// A command of the Component menu was chosen.
    tool: Option<Action>,
}

/// The scripts that can be chosen, each as the list names it: by its file,
/// or by its path where another has the same file name.
pub(in crate::scene_editor) fn script_choices(
    assets: &rot_assets::AssetStore,
) -> Vec<(&rot_assets::AssetInfo, &str)> {
    let scripts: Vec<_> = assets
        .infos()
        .filter(|info| {
            info.kind == rot_assets::AssetKind::Script
                && info.status == rot_assets::AssetStatus::Ready
        })
        .collect();
    let mut names = BTreeMap::new();
    for info in &scripts {
        *names.entry(script_filename(&info.source)).or_insert(0usize) += 1;
    }
    let named = scripts.into_iter().map(|info| {
        let basename = script_filename(&info.source);
        let label = if names[basename] > 1 {
            info.source.as_str()
        } else {
            basename
        };
        (info, label)
    });
    named.collect()
}

fn chosen(ui: &mut egui::Ui, label: &str, script: Option<(&str, &str)>) -> bool {
    // Asset refreshes and changes to the object can reorder the choices.
    // Keep focus with the entry and never transfer it to its replacement.
    let key = script.map_or(("component", label), |(id, _)| ("script", id));
    let scope = egui::UiBuilder::new().scope_id(ui.make_persistent_id(key));
    let response = ui
        .scope_builder(scope, |ui| {
            if script.is_some() {
                ui.add(egui::Button::new(label).truncate())
            } else {
                ui.button(label)
            }
        })
        .inner;
    match script {
        Some((id, _)) => mark_script(ui, id, &response),
        None => mark_choice(ui, label, &response),
    }
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    let clicked = response.clicked();
    if let Some((_, path)) = script {
        if response.has_focus() && ui.is_rect_visible(response.rect) {
            // Leave every choice visible and clickable when the user
            // switches from the keyboard to the mouse.
            let mut tip = egui::Tooltip::for_widget(&response);
            tip.popup = tip.popup.align(egui::RectAlign::RIGHT_START);
            tip.show(|ui| ui.label(path));
        } else {
            response.on_hover_text(path);
        }
    }
    clicked
}

impl ComponentPicker {
    /// The command under the components chosen since the last call.
    pub(in crate::scene_editor) fn take_tool(&mut self) -> Option<Action> {
        self.tool.take()
    }

    pub(in crate::scene_editor) fn show(
        &mut self,
        ui: &mut egui::Ui,
        owner: &ObjectNode,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Option<AddComponent> {
        self.show_with_label(ui, Text::ComponentAdd, owner, assets)
    }

    pub(in crate::scene_editor) fn show_with_label(
        &mut self,
        ui: &mut egui::Ui,
        label: Text,
        owner: &ObjectNode,
        assets: Option<&rot_assets::AssetStore>,
    ) -> Option<AddComponent> {
        let mut add = None;
        let mut enter_script_picker = false;
        let mut sizing = false;
        let contents = |ui: &mut egui::Ui| {
            sizing = ui.is_sizing_pass();
            if self.picking_script {
                ui.label(Text::ChooseScript.plain());
            }
            let field = ui.make_persistent_id("component_search");
            if !self.open && !sizing {
                // Start accepting text on the first visible frame.
                ui.memory_mut(|memory| memory.request_focus(field));
            }
            let hint = if self.picking_script {
                Text::ComponentSearchScripts
            } else {
                Text::ComponentSearch
            };
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .id(field)
                    .event_filter(egui::EventFilter {
                        horizontal_arrows: true,
                        ..Default::default()
                    })
                    .hint_text(hint.plain()),
            );
            let submit = (edit.has_focus() || edit.lost_focus())
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            if submit {
                // With no result, let the creator keep correcting the query.
                edit.request_focus();
            }
            let search = self.search.trim().to_ascii_lowercase();

            // Reserve the anchor, title and search on either side. Use whole
            // rows so the first and last scroll positions keep labels intact.
            let gap = ui.spacing().item_spacing.y;
            let row = ui.spacing().interact_size.y + gap;
            let rows = (ui.ctx().content_rect().height() * 0.5 / row).floor() - 3.;
            let height = rows.max(1.) * row - gap;
            // A new result set starts at its first row, even during
            // an animated jump to the previous list's last entry.
            if !self.open || edit.changed() {
                if let Some(id) = self.scroll_id {
                    egui::scroll_area::State::default().store(ui.ctx(), id);
                }
            }
            let list = egui::ScrollArea::vertical()
                .id_salt("component_choices")
                .min_scrolled_height(height)
                .max_height(height);
            let choices = ui_kit::visible_scrollbar(ui, list, |ui| {
                if self.picking_script {
                    let scripts = assets.map(script_choices).unwrap_or_default();
                    let mut found = false;
                    for (info, label) in scripts
                        .into_iter()
                        .filter(|(info, _)| info.source.to_ascii_lowercase().contains(&search))
                    {
                        found = true;
                        let selected = chosen(ui, label, Some((&info.id, &info.source)));
                        if selected || (submit && add.is_none()) {
                            add = Some(AddComponent::Script {
                                source: info.id.clone(),
                                owner: owner.id.clone(),
                            });
                            ui.close();
                            break;
                        }
                    }
                    if !found {
                        ui.label(Text::ComponentNoScriptFiles.plain());
                    }
                    return;
                }
                let has_rigid_body = owner
                    .components
                    .iter()
                    .any(|component| matches!(component.kind, Component::RigidBody { .. }));
                let has_cc = owner.components.iter().any(|component| {
                    matches!(component.kind, Component::CharacterController { .. })
                });
                for kind in [
                    AddComponent::MeshRenderer,
                    AddComponent::Foliage,
                    AddComponent::AudioSource,
                    AddComponent::AudioListener,
                    AddComponent::AudioReverbZone,
                    AddComponent::PostProcessVolume,
                    AddComponent::CameraArea,
                    AddComponent::ParticleSystem,
                    AddComponent::SpriteRenderer,
                    AddComponent::Tilemap,
                    AddComponent::Water,
                    AddComponent::Decal,
                    AddComponent::LensFlare,
                    AddComponent::Light2d,
                    AddComponent::LineRenderer,
                    AddComponent::TrailRenderer,
                    AddComponent::TwoBoneIk,
                    AddComponent::LookAt,
                    AddComponent::Vehicle,
                    AddComponent::UiButton,
                    AddComponent::UiSlider,
                    AddComponent::UiToggle,
                    AddComponent::UiInputField,
                    AddComponent::UiLayout,
                    AddComponent::UiDropdown,
                    AddComponent::UiOnScreenControl,
                    AddComponent::Collider,
                    AddComponent::RigidBody,
                    AddComponent::Joint,
                    AddComponent::CharacterController,
                    AddComponent::ForceVolume,
                    AddComponent::WindZone,
                    AddComponent::Breakable,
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
                    AddComponent::LightProbeVolume,
                    AddComponent::KeepAcrossScenes,
                    AddComponent::Path,
                    AddComponent::PathMesh,
                    AddComponent::TargetGroup,
                    AddComponent::WorldPart,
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
                            | AddComponent::UiOnScreenControl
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
                                    | Component::UiOnScreenControl(_)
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
                    if matches!(kind, AddComponent::PathMesh)
                        && owner
                            .components
                            .iter()
                            .any(|part| matches!(part.kind, Component::PathMesh(_)))
                    {
                        continue;
                    }
                    if matches!(kind, AddComponent::Path)
                        && owner
                            .components
                            .iter()
                            .any(|part| matches!(part.kind, Component::Path(_)))
                    {
                        continue;
                    }
                    if matches!(kind, AddComponent::WorldPart)
                        && rot_scene::world_part::part_of(&owner.components).is_some()
                    {
                        continue;
                    }
                    // A group moves its object, so it takes a root object
                    // without physics, and one group on it.
                    if matches!(kind, AddComponent::TargetGroup)
                        && (owner.parent.is_some()
                            || owner.components.iter().any(|part| {
                                matches!(
                                    part.kind,
                                    Component::TargetGroup(_)
                                        | Component::RigidBody { .. }
                                        | Component::Collider { .. }
                                        | Component::CharacterController { .. }
                                )
                            }))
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
                    if matches!(kind, AddComponent::CharacterController)
                        && (has_cc || has_rigid_body)
                    {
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
                    // One Look At per bone.
                    if matches!(kind, AddComponent::LookAt)
                        && owner
                            .components
                            .iter()
                            .any(|part| matches!(part.kind, Component::LookAt(_)))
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
                    if !component_workspace::component_water::can_add(&kind, owner)
                        || !component_workspace::component_decal::can_add(&kind, owner)
                        || !component_workspace::component_lens_flare::can_add(&kind, owner)
                    {
                        continue;
                    }
                    if matches!(kind, AddComponent::NetSync)
                        && !component_workspace::component_net_sync::can_add(owner)
                    {
                        continue;
                    }
                    if kind.label().plain().to_ascii_lowercase().contains(&search)
                        && (chosen(ui, kind.label().plain(), None) || submit && add.is_none())
                    {
                        add = Some(kind);
                        ui.close();
                    }
                }
                if Text::ComponentScript
                    .plain()
                    .to_ascii_lowercase()
                    .contains(&search)
                    && (chosen(ui, Text::ComponentScript.plain(), None) || submit && add.is_none())
                {
                    // Keep typing in the same field even on the first script frame.
                    edit.request_focus();
                    enter_script_picker = true;
                }
                // Component > Create Ragdoll, on an Animator's object,
                // Create Pieces, on one with a mesh, and Flatten Along Path,
                // on one with a Path Mesh.
                if label == Text::ComponentMenu {
                    let has = |wanted: fn(&Component) -> bool| {
                        owner.components.iter().any(|part| wanted(&part.kind))
                    };
                    let mut first = true;
                    for (name, action, offered) in [
                        (
                            Text::LabelCreateRagdoll,
                            Action::CreateRagdoll,
                            has(|part| matches!(part, Component::Animator { .. })),
                        ),
                        (
                            Text::LabelCreatePieces,
                            Action::CreatePieces,
                            has(|part| matches!(part, Component::MeshRenderer { .. }))
                                && !has(|part| matches!(part, Component::PathMesh(_))),
                        ),
                        (
                            Text::PathMeshFlatten,
                            Action::FlattenAlongPath,
                            cfg!(any(target_os = "linux", windows))
                                && has(|part| matches!(part, Component::PathMesh(_))),
                        ),
                    ] {
                        if !offered || !name.plain().to_ascii_lowercase().contains(&search) {
                            continue;
                        }
                        if std::mem::take(&mut first) {
                            ui.separator();
                        }
                        if chosen(ui, name.plain(), None)
                            || submit
                                && add.is_none()
                                && self.tool.is_none()
                                && !enter_script_picker
                        {
                            self.tool = Some(action);
                            ui.close();
                        }
                    }
                }
            });
            self.scroll_id = Some(choices.id);
        };
        // Script opens a second page in the same menu. Only a final choice
        // closes it from inside, so the search field also stays usable.
        let config = egui::menu::MenuConfig::find(ui)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
        let (button, popup) = if egui::menu::is_in_menu(ui) {
            egui::menu::SubMenuButton::new(label.plain())
                .config(config)
                .ui(ui, contents)
        } else {
            egui::menu::MenuButton::new(label.plain())
                .config(config)
                .ui(ui, contents)
        };
        mark_for_tutorial(ui, label.plain(), &button);
        if label == Text::ComponentAdd {
            button.on_hover_text(Text::ComponentAddTip.plain());
        }
        let visible = popup.is_some_and(|p| !p.response.should_close())
            && add.is_none()
            && self.tool.is_none();
        // A menu bar opens the popup in a hidden sizing pass. It can drop
        // focus when the rest of the editor handles the opening click.
        self.open = visible && !sizing && !enter_script_picker;
        if !self.open {
            self.search.clear();
        }
        self.picking_script = visible && (enter_script_picker || self.picking_script);
        add
    }
}
