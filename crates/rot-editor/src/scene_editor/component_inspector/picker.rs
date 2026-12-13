//! Add Component and Choose Script share one popup and one search field.
use super::{script_filename, AddComponent, Component, ObjectNode, RigidBodyType, Text};
use crate::{scene_editor::component_workspace, ui_kit};
use eframe::egui;
use std::collections::BTreeMap;

#[derive(Default)]
pub(in crate::scene_editor) struct ComponentPicker {
    search: String,
    open: bool,
    picking_script: bool,
    /// Component > Create Ragdoll was chosen.
    ragdoll: bool,
}

fn chosen(response: egui::Response) -> bool {
    if response.gained_focus() {
        response.scroll_to_me(None);
    }
    response.clicked()
}

impl ComponentPicker {
    /// Whether Create Ragdoll was chosen since the last call.
    pub(in crate::scene_editor) fn take_ragdoll(&mut self) -> bool {
        std::mem::take(&mut self.ragdoll)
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
            let mut list = egui::ScrollArea::vertical()
                .id_salt(("component_choices", self.picking_script))
                .min_scrolled_height(height)
                .max_height(height);
            if !self.open || edit.changed() {
                list = list.vertical_scroll_offset(0.);
            }
            ui_kit::visible_scrollbar(ui, list, |ui| {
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
                        let selected = chosen(
                            ui.add(egui::Button::new(label).truncate())
                                .on_hover_text(&info.source),
                        );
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
                    {
                        continue;
                    }
                    if matches!(kind, AddComponent::NetSync)
                        && !component_workspace::component_net_sync::can_add(owner)
                    {
                        continue;
                    }
                    if kind.label().plain().to_ascii_lowercase().contains(&search)
                        && (chosen(ui.button(kind.label().plain())) || submit && add.is_none())
                    {
                        add = Some(kind);
                        ui.close();
                    }
                }
                if Text::ComponentScript
                    .plain()
                    .to_ascii_lowercase()
                    .contains(&search)
                    && (chosen(ui.button(Text::ComponentScript.plain())) || submit && add.is_none())
                {
                    // Keep typing in the same field even on the first script frame.
                    edit.request_focus();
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
                    if chosen(ui.button(Text::LabelCreateRagdoll.plain()))
                        || submit && add.is_none() && !enter_script_picker
                    {
                        self.ragdoll = true;
                        ui.close();
                    }
                }
            });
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
        // A menu bar opens the popup in a hidden sizing pass. It can drop
        // focus when the rest of the editor handles the opening click.
        self.open = visible && !sizing && !enter_script_picker;
        if !self.open {
            self.search.clear();
        }
        if enter_script_picker || !visible {
            self.picking_script = enter_script_picker;
        }
        add
    }
}
