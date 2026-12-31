use super::{component_on_screen, component_text_preview};
use super::{Action, ComponentWorkspace, ObjectNode, Text, Transform};
use crate::scene_editor::{combo_focus::ComboFocus, component_field};
use crate::ui_kit;
use eframe::egui;
use rot_assets::{AssetKind, AssetStatus, AssetStore, TextureRole};
use rot_scene::component_scene::{Component, ComponentInstance};
use rot_scene::game_ui::follow::{UiFollow, MAX_FOLLOW_OFFSET};
use rot_scene::game_ui::{
    UiAlignX, UiAlignY, UiButton, UiCanvas, UiFillDirection, UiImage, UiImageDrawAs, UiInputField,
    UiRect, UiSlider, UiText, UiToggle,
};
use rot_scene::game_ui::{
    UiDropdown, UiDropdownOption, UiInputContentType, UiInputLineType, UiOnScreenKind,
};
use std::ops::RangeInclusive;
use std::sync::Arc;

impl ComponentWorkspace {
    pub(super) fn create_game_ui(&mut self, action: Action) {
        if !self.apply() || self.ai_transition_pending() {
            return;
        }
        let result = (|| -> Result<(), rot_scene::SceneError> {
            let (id, _) = self.fresh_object_ids(None, "ui")?;
            let component = |owner: &str, suffix: &str, kind| ComponentInstance {
                id: format!("{owner}-{suffix}"),
                enabled: true,
                kind,
            };
            let object = |id, name: &str, parent, components| ObjectNode {
                tags: Vec::new(),
                layer: 0,
                layer_generation: 0,
                id,
                name: name.into(),
                parent,
                enabled: true,
                transform: Transform::default(),
                components,
            };
            let canvas = |id: String| {
                let kind = component(&id, "canvas", Component::UiCanvas(UiCanvas::default()));
                object(id, Text::UiCanvas.plain(), None, vec![kind])
            };
            let mut objects = Vec::new();
            let mut on_screen = None;
            let kind = match action {
                Action::CreateCanvas => {
                    objects.push(canvas(id.clone()));
                    None
                }
                // On the selected object, as a door's panel or a bar over
                // someone's head; a canvas inside a canvas would be part of
                // the outer one.
                Action::CreateWorldCanvas => {
                    let existing = &self.session.scene().objects;
                    let parent = self.selected_index.filter(|&selected| {
                        !std::iter::successors(Some(selected), |&index| self.parents[index]).any(
                            |index| {
                                (existing[index].components.iter())
                                    .any(|part| matches!(part.kind, Component::UiCanvas(_)))
                            },
                        )
                    });
                    let kind = Component::UiCanvas(UiCanvas {
                        reference_height: 360.0,
                        world: Some(Default::default()),
                        ..Default::default()
                    });
                    objects.push(object(
                        id.clone(),
                        action.label(),
                        parent.map(|index| existing[index].id.clone()),
                        vec![component(&id, "canvas", kind)],
                    ));
                    None
                }
                Action::CreateUiText => Some(Component::UiText(UiText {
                    text: Text::UiCaption.plain().into(),
                    ..UiText::default()
                })),
                Action::CreateUiButton => Some(Component::UiImage(UiImage {
                    color: [0.2, 0.24, 0.28, 1.0],
                    ..UiImage::default()
                })),
                // A slider's track: a dark bar the slider fills over.
                Action::CreateUiSlider => Some(Component::UiImage(UiImage {
                    color: [0.2, 0.24, 0.28, 1.0],
                    ..UiImage::default()
                })),
                // A toggle's box: a light square the check mark is drawn on.
                Action::CreateUiToggle => Some(Component::UiImage(UiImage::default())),
                // An input field's background: a light box the text sits on.
                Action::CreateUiInputField => Some(Component::UiImage(UiImage::default())),
                // A dropdown's box: a light box its choice is written on.
                Action::CreateUiDropdown => Some(Component::UiImage(UiImage::default())),
                Action::CreateUiImage => Some(Component::UiImage(UiImage::default())),
                Action::CreateOnScreenStick => {
                    on_screen = Some(component_on_screen::created(
                        UiOnScreenKind::Stick,
                        &self.input_action_map,
                    ));
                    on_screen.as_ref().map(|(_, kind)| kind.clone())
                }
                Action::CreateOnScreenButton => {
                    on_screen = Some(component_on_screen::created(
                        UiOnScreenKind::Button,
                        &self.input_action_map,
                    ));
                    on_screen.as_ref().map(|(_, kind)| kind.clone())
                }
                _ => unreachable!("UI creation action"),
            };
            if let Some(kind) = kind {
                let existing = &self.session.scene().objects;
                // A canvas may sit under a plain parent, so the selection is
                // inside a canvas when it or any parent holds one.
                let canvas_root = |object: &ObjectNode| {
                    object
                        .components
                        .iter()
                        .any(|component| matches!(component.kind, Component::UiCanvas(_)))
                };
                let preferred = self.selected_index.and_then(|selected| {
                    std::iter::successors(Some(selected), |&index| self.parents[index])
                        .any(|index| canvas_root(&existing[index]))
                        .then(|| existing[selected].id.clone())
                });
                let parent = preferred
                    .or_else(|| {
                        existing
                            .iter()
                            .find(|object| canvas_root(object))
                            .map(|object| object.id.clone())
                    })
                    .unwrap_or_else(|| {
                        let canvas_id = format!("{id}-root");
                        objects.push(canvas(canvas_id.clone()));
                        canvas_id
                    });
                let rect = if let Some((rect, _)) = on_screen {
                    rect
                } else if action == Action::CreateUiSlider {
                    // Unity's default slider is a 160 by 20 bar.
                    UiRect {
                        offset_min: [-80.0, -10.0],
                        offset_max: [80.0, 10.0],
                        ..UiRect::default()
                    }
                } else if action == Action::CreateUiToggle {
                    // A 24 by 24 box; its label sits to the right.
                    UiRect {
                        offset_min: [-12.0, -12.0],
                        offset_max: [12.0, 12.0],
                        ..UiRect::default()
                    }
                } else if action == Action::CreateUiInputField || action == Action::CreateUiDropdown
                {
                    // Unity's default input field is a 160 by 30 box.
                    UiRect {
                        offset_min: [-80.0, -15.0],
                        offset_max: [80.0, 15.0],
                        ..UiRect::default()
                    }
                } else {
                    UiRect::default()
                };
                let mut components = vec![
                    component(&id, "rect", Component::UiRect(rect)),
                    component(&id, "drawable", kind),
                ];
                if action == Action::CreateUiSlider {
                    components.push(component(
                        &id,
                        "slider",
                        Component::UiSlider(UiSlider::default()),
                    ));
                }
                if action == Action::CreateUiInputField {
                    components.push(component(
                        &id,
                        "input",
                        Component::UiInputField(UiInputField::default()),
                    ));
                }
                if action == Action::CreateUiDropdown {
                    components.push(component(
                        &id,
                        "dropdown",
                        Component::UiDropdown(UiDropdown::default()),
                    ));
                }
                if action == Action::CreateUiToggle {
                    components.push(component(
                        &id,
                        "toggle",
                        Component::UiToggle(UiToggle::default()),
                    ));
                    // The label hangs off the box's right edge, as tall as the box.
                    let label = format!("{id}-label");
                    let rect = UiRect {
                        anchor_min: [1.0, 0.0],
                        anchor_max: [1.0, 1.0],
                        offset_min: [8.0, 0.0],
                        offset_max: [168.0, 0.0],
                        opacity: 1.0,
                        ..UiRect::default()
                    };
                    let text = UiText {
                        text: Text::UiToggle.plain().into(),
                        align_x: UiAlignX::Left,
                        ..UiText::default()
                    };
                    objects.push(object(id.clone(), action.label(), Some(parent), components));
                    let components = vec![
                        component(&label, "rect", Component::UiRect(rect)),
                        component(&label, "drawable", Component::UiText(text)),
                    ];
                    objects.push(object(
                        label,
                        Text::UiCaption.plain(),
                        Some(id.clone()),
                        components,
                    ));
                } else if action == Action::CreateUiButton {
                    components.push(component(
                        &id,
                        "button",
                        Component::UiButton(UiButton::default()),
                    ));
                    let label = format!("{id}-label");
                    let rect = UiRect {
                        anchor_min: [0.0; 2],
                        anchor_max: [1.0; 2],
                        offset_min: [0.0; 2],
                        offset_max: [0.0; 2],
                        opacity: 1.0,
                        ..UiRect::default()
                    };
                    let text = UiText {
                        text: Text::UiButton.plain().into(),
                        ..UiText::default()
                    };
                    objects.push(object(id.clone(), action.label(), Some(parent), components));
                    let components = vec![
                        component(&label, "rect", Component::UiRect(rect)),
                        component(&label, "drawable", Component::UiText(text)),
                    ];
                    objects.push(object(
                        label,
                        Text::UiCaption.plain(),
                        Some(id.clone()),
                        components,
                    ));
                } else {
                    objects.push(object(id.clone(), action.label(), Some(parent), components));
                }
            }
            let revision = self.session.revision();
            self.session.put_objects(revision, objects)?;
            self.session.label_edit(revision, action.label());
            self.select(Some(id));
            self.refresh();
            Ok(())
        })();
        self.error = result.err().map(|error| error.to_string());
    }
}

const AXES: [(f32, f32); 4] = [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0), (0.0, 1.0)];
const PRESETS: [[Text; 4]; 4] = [
    [
        Text::UiAnchorTopLeft,
        Text::UiAnchorTopCenter,
        Text::UiAnchorTopRight,
        Text::UiAnchorTopStretch,
    ],
    [
        Text::UiAnchorMiddleLeft,
        Text::UiAnchorMiddleCenter,
        Text::UiAnchorMiddleRight,
        Text::UiAnchorMiddleStretch,
    ],
    [
        Text::UiAnchorBottomLeft,
        Text::UiAnchorBottomCenter,
        Text::UiAnchorBottomRight,
        Text::UiAnchorBottomStretch,
    ],
    [
        Text::UiAnchorStretchLeft,
        Text::UiAnchorStretchCenter,
        Text::UiAnchorStretchRight,
        Text::UiAnchorStretchBoth,
    ],
];

fn number<N: component_field::FieldNumber>(
    ui: &mut egui::Ui,
    label: Text,
    value: &mut N,
    speed: f64,
    range: RangeInclusive<N>,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
        component_field::number(ui, value, label, speed, range)
            .labelled_by(id)
            .on_hover_text(label.plain());
    });
}

pub(super) fn selection<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: Text,
    current: &mut T,
    choices: &[(T, Text)],
) {
    selection_with_hint(ui, label, current, choices, label);
}

fn selection_with_hint<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    label: Text,
    current: &mut T,
    choices: &[(T, Text)],
    hint: Text,
) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let salt = label.plain();
        let focus = ComboFocus::capture(ui, salt);
        let caption = choices
            .iter()
            .find(|(key, _)| key == current)
            .map_or(Text::UiAnchorCustom, |(_, label)| *label);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(caption.plain())
            .show_ui(ui, |ui| {
                for (key, text) in choices {
                    let option = ui.selectable_value(current, *key, text.plain());
                    #[cfg(test)]
                    component_field::remember_test_field(ui, *text, option.id);
                    if option.clicked() {
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(hint.plain())
            .on_disabled_hover_text(hint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
        focus.restore(ui, &response, chosen);
    });
}

pub(in crate::scene_editor) fn canvas_fields(
    ui: &mut egui::Ui,
    value: &mut UiCanvas,
    layers: Option<&rot_scene::physics_settings::PhysicsSettings>,
) {
    super::component_world_canvas::fields(ui, value, layers);
    if value.world.is_none() {
        flag(
            ui,
            Text::UiSafeArea,
            Text::UiSafeAreaHint,
            &mut value.safe_area,
        );
    }
    flag(
        ui,
        Text::UiMirror,
        Text::UiMirrorHint,
        &mut value.mirror_right_to_left,
    );
    number(
        ui,
        Text::UiSortOrder,
        &mut value.sort_order,
        1.0,
        i32::MIN..=i32::MAX,
    );
    number(
        ui,
        Text::UiReferenceHeight,
        &mut value.reference_height,
        1.0,
        1.0..=16384.0,
    );
}

pub(in crate::scene_editor) fn anchor_grid(ui: &mut egui::Ui, value: &mut [[f32; 2]; 2]) {
    ui_kit::property_row_with_label(ui, Text::UiAnchors.plain(), |ui, label_id| {
        let salt = Text::UiAnchors.plain();
        let focus = ComboFocus::capture(ui, salt);
        let current = *value;
        let preset = |row, col| {
            let (x0, x1) = AXES[col];
            let (y0, y1) = AXES[[2, 1, 0, 3][row]];
            [[x0, y0], [x1, y1]]
        };
        let caption = PRESETS
            .iter()
            .flatten()
            .enumerate()
            .find(|(i, _)| preset(i / 4, i % 4) == current)
            .map_or(Text::UiAnchorCustom, |(_, text)| *text);
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .height(260.0)
            .selected_text(caption.plain())
            .show_ui(ui, |ui| {
                for (row, labels) in PRESETS.iter().enumerate() {
                    ui.horizontal(|ui| {
                        for (column, label) in labels.iter().enumerate() {
                            let anchors = preset(row, column);
                            let button = ui.add(
                                egui::Button::selectable(current == anchors, "")
                                    .min_size(egui::vec2(40.0, 34.0)),
                            );
                            let outline = button.rect.shrink2(egui::vec2(8.0, 7.0));
                            let colors = crate::editor_theme::colors(ui);
                            let stroke = egui::Stroke::new(1.0, colors.secondary);
                            ui.painter().rect_stroke(
                                outline,
                                0.0,
                                stroke,
                                egui::StrokeKind::Inside,
                            );
                            let anchor = |p: [f32; 2]| {
                                egui::pos2(
                                    egui::lerp(outline.x_range(), p[0]),
                                    egui::lerp(outline.y_range(), 1.0 - p[1]),
                                )
                            };
                            let a = anchor(anchors[0]);
                            let b = anchor(anchors[1]);
                            let tint = colors.accent;
                            if a != b {
                                ui.painter().rect_stroke(
                                    egui::Rect::from_two_pos(a, b).expand(1.0),
                                    0.0,
                                    egui::Stroke::new(1.0, tint),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            ui.painter().circle_filled(a, 2.4, tint);
                            if a != b {
                                ui.painter().circle_filled(b, 2.4, tint);
                            }
                            button.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::Button,
                                    button.enabled(),
                                    current == anchors,
                                    label.plain(),
                                )
                            });
                            #[cfg(test)]
                            component_field::remember_test_field(ui, *label, button.id);
                            if button.has_focus() {
                                ui.painter().rect_stroke(
                                    button.rect,
                                    crate::ui_kit::tokens::RADIUS_CONTROL,
                                    egui::Stroke::new(2.0, ui.visuals().strong_text_color()),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            if button.on_hover_text(label.plain()).clicked() {
                                *value = anchors;
                                chosen = true;
                                ui.close();
                            }
                        }
                    });
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(salt);
        #[cfg(test)]
        component_field::remember_test_field(ui, Text::UiAnchors, response.id);
        focus.restore(ui, &response, chosen);
    });
}

pub(in crate::scene_editor) fn apply_preset(value: &mut UiRect, anchors: [[f32; 2]; 2]) {
    let old = [value.anchor_min, value.anchor_max];
    for axis in 0..2 {
        let was_stretch = old[0][axis] != old[1][axis];
        let stretch = anchors[0][axis] != anchors[1][axis];
        match (was_stretch, stretch) {
            (false, true) => {
                value.offset_min[axis] = 0.0;
                value.offset_max[axis] = 0.0;
            }
            (true, false) => {
                let fallback = UiRect::default();
                let size = fallback.offset_max[axis] - fallback.offset_min[axis];
                value.offset_min[axis] = -size * anchors[0][axis];
                value.offset_max[axis] = value.offset_min[axis] + size;
            }
            (false, false) => {
                let size = value.offset_max[axis] - value.offset_min[axis];
                let shift = (old[0][axis] - anchors[0][axis]) * size;
                value.offset_min[axis] += shift;
                value.offset_max[axis] += shift;
            }
            (true, true) => {}
        }
    }
    [value.anchor_min, value.anchor_max] = anchors;
}

/// The axes whose size a Text fits: the object's own Text, or a child's
/// with Size Parent when the object has no Layout Group.
pub(in crate::scene_editor) fn fitted_axes(
    object: &ObjectNode,
    objects: &[ObjectNode],
) -> [bool; 2] {
    let text = |object: &ObjectNode| {
        object
            .components
            .iter()
            .filter(|component| component.enabled)
            .find_map(|component| match &component.kind {
                Component::UiText(text) if text.fits() => Some(text.clone()),
                _ => None,
            })
    };
    let grouped = object
        .components
        .iter()
        .any(|component| component.enabled && matches!(component.kind, Component::UiLayout(_)));
    let child = (!grouped)
        .then(|| {
            objects
                .iter()
                .filter(|child| child.enabled && child.parent.as_deref() == Some(&object.id))
                .filter_map(text)
                .find(|text| text.fit_parent)
        })
        .flatten();
    text(object)
        .or(child)
        .map_or([false; 2], |text| [text.fit_width, text.fit_height])
}

/// `fitted` axes take their size from a Text: their size fields are read
/// only, with a note saying why.
///
/// `owner` is the element's object and `objects` its scene, for Follow.
pub(in crate::scene_editor) fn rect_fields(
    ui: &mut egui::Ui,
    value: &mut UiRect,
    fitted: [bool; 2],
    owner: &str,
    objects: &[ObjectNode],
) {
    let mut anchors = [value.anchor_min, value.anchor_max];
    let before = anchors;
    anchor_grid(ui, &mut anchors);
    if anchors != before {
        apply_preset(value, anchors);
        component_field::note(ui, Text::UiAnchors);
    }

    let stretch = [0, 1].map(|axis| value.anchor_min[axis] != value.anchor_max[axis]);
    let mut coordinates = [0, 1].map(|axis| {
        if stretch[axis] {
            [value.offset_min[axis], -value.offset_max[axis]]
        } else {
            [
                (value.offset_min[axis] + value.offset_max[axis]) / 2.0,
                value.offset_max[axis] - value.offset_min[axis],
            ]
        }
    });
    let before = coordinates;
    let labels = [
        if stretch[0] {
            [Text::UiLeft, Text::UiRight]
        } else {
            [Text::UiPosX, Text::UiWidth]
        },
        if stretch[1] {
            [Text::UiTop, Text::UiBottom]
        } else {
            [Text::UiPosY, Text::UiHeight]
        },
    ];
    for (axis, index) in [
        (0, 0),
        (1, usize::from(stretch[1])),
        (0, 1),
        (1, usize::from(!stretch[1])),
    ] {
        let label = if stretch[1] && axis == 1 {
            labels[axis][1 - index]
        } else {
            labels[axis][index]
        };
        let min = if index == 1 && !stretch[axis] {
            0.0
        } else {
            -1e6
        };
        // A stretched axis's two edges both hold its size.
        let sized = fitted[axis] && (index == 1 || stretch[axis]);
        ui.add_enabled_ui(!sized, |ui| {
            number(ui, label, &mut coordinates[axis][index], 1.0, min..=1e6);
        });
    }
    if fitted.contains(&true) {
        ui.label(egui::RichText::new(Text::UiFitDriven.plain()).weak())
            .on_hover_text(Text::UiFitDriven.plain());
    }
    for (axis, [first, second]) in coordinates.into_iter().enumerate() {
        if [first, second] != before[axis] {
            if stretch[axis] {
                value.offset_min[axis] = first;
                value.offset_max[axis] = -second;
            } else {
                value.offset_min[axis] = first - second / 2.0;
                value.offset_max[axis] = first + second / 2.0;
            }
        }
    }
    number(ui, Text::UiOpacity, &mut value.opacity, 0.01, 0.0..=1.0);
    flag(
        ui,
        Text::UiClipChildren,
        Text::UiClipChildrenHint,
        &mut value.clip_children,
    );
    follow_fields(ui, &mut value.follow, owner, objects);
}

/// Whether an element sits inside another element, where Follow does nothing.
fn nested(owner: &str, objects: &[ObjectNode]) -> bool {
    let find = |id: &str| objects.iter().find(|object| object.id == id);
    let mut parent = find(owner).and_then(|object| object.parent.as_deref());
    // A scene's parents never loop; the bound keeps a broken one finite.
    for _ in 0..objects.len() {
        let Some(object) = parent.and_then(find) else {
            return false;
        };
        for part in object.components.iter().filter(|part| part.enabled) {
            match part.kind {
                Component::UiCanvas(_) => return false,
                Component::UiRect(_) => return true,
                _ => {}
            }
        }
        parent = object.parent.as_deref();
    }
    false
}

/// Whether an object's element sits directly under its Canvas.
pub(in crate::scene_editor) fn top_level(owner: usize, objects: &[ObjectNode]) -> bool {
    objects
        .get(owner)
        .is_some_and(|object| !nested(&object.id, objects))
}

/// The object an element follows, then its offset and hiding while it
/// follows one. A nested element shows them only when it already has one,
/// with a note that they do nothing there.
fn follow_fields(
    ui: &mut egui::Ui,
    value: &mut Option<UiFollow>,
    owner: &str,
    objects: &[ObjectNode],
) {
    let nested = nested(owner, objects);
    if nested && value.is_none() {
        return;
    }
    let choices: Vec<_> = objects
        .iter()
        .filter(|object| {
            object.id != owner
                && !object
                    .components
                    .iter()
                    .any(|part| matches!(part.kind, Component::UiCanvas(_) | Component::UiRect(_)))
        })
        .collect();
    let mut target = value.as_ref().map(|follow| follow.object.clone());
    crate::scene_editor::component_two_bone_ik::object_field(
        ui,
        Text::UiFollow,
        Text::UiFollowHint,
        &format!("ui-follow-{owner}"),
        &mut target,
        &choices,
    );
    match (target, &mut *value) {
        (None, value) => *value = None,
        (Some(id), Some(follow)) => {
            if follow.object != id {
                follow.object = id;
            }
        }
        (Some(id), value) => *value = Some(UiFollow::new(id)),
    }
    if let Some(follow) = value {
        ui_kit::with_row_tip(ui, Some(Text::UiFollowOffsetHint.plain()), |ui| {
            super::component_inspector::vector(
                ui,
                Text::UiFollowOffset,
                &mut follow.offset,
                0.05,
                -MAX_FOLLOW_OFFSET..=MAX_FOLLOW_OFFSET,
            );
        });
        flag(
            ui,
            Text::UiFollowHide,
            Text::UiFollowHideHint,
            &mut follow.hide_behind_camera,
        );
        if nested {
            ui.label(egui::RichText::new(Text::UiFollowNested.plain()).weak())
                .on_hover_text(Text::UiFollowNested.plain());
        }
    }
}

pub(super) fn color(ui: &mut egui::Ui, label: Text, value: &mut [f32; 4]) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let mut edited = *value;
        if ui
            .color_edit_button_rgba_unmultiplied(&mut edited)
            .labelled_by(label_id)
            .on_hover_text(label.plain())
            .changed()
        {
            *value = edited;
            component_field::note(ui, label);
        }
    });
}

pub(in crate::scene_editor) fn text_fields(ui: &mut egui::Ui, value: &mut UiText) {
    ui_kit::property_row_with_label(ui, Text::UiCaption.plain(), |ui, label| {
        let width = ui.available_width();
        let font = component_text_preview::field_font(ui, &value.text, false);
        component_field::text(ui, &mut value.text, |field| {
            field
                .font(font)
                .char_limit(rot_scene::game_ui::MAX_UI_TEXT_BYTES)
                .desired_width(width)
        })
        .labelled_by(label)
        .on_hover_text(Text::UiCaptionHint.plain());
    });
    component_text_preview::caption(ui, &value.text, value.rich_text, &value.font);
    ui_kit::property_row_with_label(ui, Text::UiLocalizationKey.plain(), |ui, label| {
        let width = ui.available_width();
        component_field::text(ui, &mut value.key, |field| {
            field
                .char_limit(rot_scene::game_ui::MAX_UI_KEY_BYTES)
                .desired_width(width)
        })
        .labelled_by(label)
        .on_hover_text(Text::UiLocalizationKeyHint.plain());
    });
    number(
        ui,
        Text::UiFontSize,
        &mut value.font_size,
        1.0,
        1.0..=1024.0,
    );
    color(ui, Text::UiColor, &mut value.color);
    selection(
        ui,
        Text::UiHorizontalAlignment,
        &mut value.align_x,
        &[
            (UiAlignX::Left, Text::UiLeft),
            (UiAlignX::Center, Text::UiCenter),
            (UiAlignX::Right, Text::UiRight),
            (UiAlignX::Start, Text::UiLanguageStart),
        ],
    );
    selection(
        ui,
        Text::UiVerticalAlignment,
        &mut value.align_y,
        &[
            (UiAlignY::Top, Text::UiTop),
            (UiAlignY::Center, Text::UiCenter),
            (UiAlignY::Bottom, Text::UiBottom),
        ],
    );
    ui_kit::property_row_with_label(ui, Text::UiWrap.plain(), |ui, label| {
        ui.checkbox(&mut value.wrap, "")
            .labelled_by(label)
            .on_hover_text(Text::UiWrap.plain());
    });
    font_field(ui, &mut value.font);
    flag(ui, Text::UiRich, Text::UiRichHint, &mut value.rich_text);
    if value.rich_text {
        face_field(
            ui,
            &mut value.bold_font,
            (Text::UiBoldFont, Text::UiBoldFontHint),
            "ui-text-bold-font",
        );
        face_field(
            ui,
            &mut value.italic_font,
            (Text::UiItalicFont, Text::UiItalicFontHint),
            "ui-text-italic-font",
        );
    }
    flag(
        ui,
        Text::UiFitWidth,
        Text::UiFitWidthHint,
        &mut value.fit_width,
    );
    flag(
        ui,
        Text::UiFitHeight,
        Text::UiFitHeightHint,
        &mut value.fit_height,
    );
    if value.fits() {
        for (label, side) in [Text::UiFitPaddingX, Text::UiFitPaddingY]
            .into_iter()
            .zip(&mut value.fit_padding)
        {
            ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
                component_field::number(ui, side, label, 1.0, 0.0..=UiText::MAX_FIT_PADDING)
                    .labelled_by(id)
                    .on_hover_text(Text::UiFitPaddingHint.plain());
            });
        }
        flag(
            ui,
            Text::UiFitParent,
            Text::UiFitParentHint,
            &mut value.fit_parent,
        );
    }
}

/// A checkbox row whose change is one Undo step named after it.
pub(super) fn flag(ui: &mut egui::Ui, label: Text, hint: Text, value: &mut bool) {
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let response = ui
            .checkbox(value, "")
            .labelled_by(label_id)
            .on_hover_text(hint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
        if response.changed() {
            component_field::note(ui, label);
        }
    });
}

fn font_choices_id() -> egui::Id {
    egui::Id::unique("rot-game-font-choices")
}

/// The Game Fonts the Font field lists, from Project Settings > Localization.
pub(in crate::scene_editor) fn set_font_choices(ctx: &egui::Context, paths: Vec<String>) {
    ctx.data_mut(|data| data.insert_temp(font_choices_id(), Arc::new(paths)));
}

/// Font: Default first, then each of the project's Game Fonts. A path not
/// in the list shows as such until another is chosen.
fn font_field(ui: &mut egui::Ui, font: &mut String) {
    face_field(ui, font, (Text::UiFont, Text::UiFontHint), "ui-text-font");
}

/// A Game Font choice under `label`, with `hint` as its tip.
fn face_field(ui: &mut egui::Ui, font: &mut String, (label, hint): (Text, Text), salt: &str) {
    let choices: Arc<Vec<String>> = ui
        .ctx()
        .data(|data| data.get_temp(font_choices_id()))
        .unwrap_or_default();
    ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
        let focus = ComboFocus::capture(ui, salt);
        let caption = if font.is_empty() {
            Text::UiFontDefault.plain().to_owned()
        } else if choices.contains(font) {
            font.clone()
        } else {
            Text::UiFontNotListed.plain().replace("{path}", font)
        };
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt(salt)
            .width(ui.available_width())
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(font.is_empty(), Text::UiFontDefault.plain())
                    .clicked()
                {
                    font.clear();
                    chosen = true;
                    ui.close();
                }
                for path in choices.iter() {
                    if ui.selectable_label(font == path, path).clicked() {
                        path.clone_into(font);
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(hint.plain());
        #[cfg(test)]
        component_field::remember_test_field(ui, label, response.id);
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, label);
        }
    });
}

pub(in crate::scene_editor) fn image_fields(
    ui: &mut egui::Ui,
    value: &mut UiImage,
    assets: Option<&AssetStore>,
) {
    texture_field(ui, &mut value.texture, assets, false);
    // Borders are texture pixels: each pair fits within the texture.
    let size = value
        .texture
        .as_deref()
        .and_then(|id| assets?.texture(id))
        .map(|texture| [texture.width as f32, texture.height as f32]);
    image_values(ui, value);
    slice_fields(ui, value, size);
}

/// Why a changed Sliced Image's borders do not fit its texture, naming the
/// component: left and right must fit the width, top and bottom the height.
/// None when they fit, or the texture is not loaded.
pub(super) fn image_border_problem(
    assets: Option<&AssetStore>,
    before: &ObjectNode,
    object: &ObjectNode,
) -> Option<String> {
    object.components.iter().find_map(|component| {
        let Component::UiImage(image) = &component.kind else {
            return None;
        };
        let texture = image.texture.as_deref()?;
        if image.draw_as != UiImageDrawAs::Sliced {
            return None;
        }
        let unchanged = before.components.iter().any(|prior| {
            prior.id == component.id
                && matches!(&prior.kind, Component::UiImage(prior)
                    if prior.texture == image.texture
                        && prior.draw_as == image.draw_as
                        && prior.border == image.border)
        });
        if unchanged {
            return None;
        }
        let size = assets?.texture(texture)?;
        (!image.border_fits(size.width, size.height)).then(|| {
            let [left, right, top, bottom] = image.border;
            format!(
                "Image {} border left {left} + right {right} must fit width {}, and top {top} + bottom {bottom} height {}.",
                component.id, size.width, size.height
            )
        })
    })
}

/// Draw As, and for a Sliced image its borders and Fill Center. A border
/// stays within the texture's size less the opposite border.
fn slice_fields(ui: &mut egui::Ui, value: &mut UiImage, texture: Option<[f32; 2]>) {
    selection(
        ui,
        Text::UiDrawAs,
        &mut value.draw_as,
        &[
            (UiImageDrawAs::Simple, Text::UiDrawSimple),
            (UiImageDrawAs::Sliced, Text::UiDrawSliced),
        ],
    );
    if value.draw_as != UiImageDrawAs::Sliced {
        return;
    }
    let limit = |axis: usize, other: f32| {
        texture.map_or(UiImage::MAX_BORDER, |size| (size[axis] - other).max(0.0))
    };
    let [left, right, top, bottom] = value.border;
    let ranges = [
        limit(0, right),
        limit(0, left),
        limit(1, bottom),
        limit(1, top),
    ];
    for (index, label) in [
        Text::UiBorderLeft,
        Text::UiBorderRight,
        Text::UiBorderTop,
        Text::UiBorderBottom,
    ]
    .into_iter()
    .enumerate()
    {
        number(
            ui,
            label,
            &mut value.border[index],
            1.0,
            0.0..=ranges[index],
        );
    }
    ui_kit::property_row_with_label(ui, Text::UiFillCenter.plain(), |ui, label| {
        if ui
            .checkbox(&mut value.fill_center, "")
            .labelled_by(label)
            .on_hover_text(Text::UiFillCenter.plain())
            .changed()
        {
            component_field::note(ui, Text::UiFillCenter);
        }
    });
}

pub(in crate::scene_editor) fn texture_field(
    ui: &mut egui::Ui,
    texture: &mut Option<String>,
    assets: Option<&AssetStore>,
    mixed: bool,
) -> bool {
    let words = (Text::UiTexture, Text::UiTextureHint);
    texture_row(ui, texture, assets, mixed, words)
}

/// A Base Color texture picker with its own name and hint.
pub(in crate::scene_editor) fn texture_row(
    ui: &mut egui::Ui,
    texture: &mut Option<String>,
    assets: Option<&AssetStore>,
    mixed: bool,
    (name, hint): (Text, Text),
) -> bool {
    ui_kit::property_row_with_label(ui, name.plain(), |ui, label| {
        use super::{asset_panel::AssetDrag, component_declared_properties::ReferenceKind};
        let caption = texture
            .as_deref()
            .map(|id| {
                assets
                    .and_then(|store| store.asset_info(id))
                    .map_or(id, |info| {
                        info.source.rsplit('/').next().unwrap_or(&info.source)
                    })
            })
            .unwrap_or(Text::UiNoTexture.plain());
        let caption = if mixed {
            Text::ComponentMixed.plain()
        } else {
            caption
        };
        let focus = ComboFocus::capture(ui, "ui-image");
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt("ui-image")
            .width(ui.available_width())
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(!mixed && texture.is_none(), Text::UiNoTexture.plain())
                    .clicked()
                {
                    *texture = None;
                    chosen = true;
                    ui.close();
                }
                if let Some(store) = assets {
                    for info in store.infos().filter(|info| {
                        info.kind == AssetKind::Texture
                            && info.status == AssetStatus::Ready
                            && store
                                .texture(&info.id)
                                .is_some_and(|texture| texture.role == TextureRole::BaseColor)
                    }) {
                        if ui
                            .selectable_label(
                                !mixed && texture.as_ref() == Some(&info.id),
                                &info.source,
                            )
                            .clicked()
                        {
                            *texture = Some(info.id.clone());
                            chosen = true;
                            ui.close();
                        }
                    }
                }
            })
            .response
            .labelled_by(label)
            .on_hover_text(hint.plain());
        focus.restore(ui, &response, chosen);
        if let Some(drag) = response.dnd_hover_payload::<AssetDrag>() {
            if let Some(id) = drag
                .reference_id(assets, ReferenceKind::Asset)
                .filter(|id| {
                    assets
                        .and_then(|store| store.texture(id))
                        .is_some_and(|texture| texture.role == TextureRole::BaseColor)
                })
            {
                if AssetDrag::released(ui, &response).is_some() {
                    *texture = Some(id.to_owned());
                    chosen = true;
                }
            }
        }
        if chosen {
            component_field::note(ui, name);
        }
        chosen
    })
}

pub(in crate::scene_editor) fn image_play_fields(ui: &mut egui::Ui, value: &mut UiImage) {
    if let Some(texture) = &value.texture {
        ui_kit::property_row(ui, Text::UiTexture.plain(), |ui| {
            ui.add(egui::Label::new(texture).truncate())
                .on_hover_text(texture);
        });
    }
    image_values(ui, value);
    slice_fields(ui, value, None);
}

pub(in crate::scene_editor) fn button_fields(ui: &mut egui::Ui, value: &mut UiButton) {
    if crate::ui_kit::checkbox_row(ui, &mut value.interactable, Text::UiInteractable.plain())
        .changed()
    {
        component_field::note(ui, Text::UiInteractable);
    }
    for (label, tint) in [
        (Text::UiNormalTint, &mut value.normal),
        (Text::UiHighlightedTint, &mut value.highlighted),
        (Text::UiPressedTint, &mut value.pressed),
        (Text::UiDisabledTint, &mut value.disabled),
    ] {
        color(ui, label, tint);
    }
}

pub(in crate::scene_editor) fn layout_fields(
    ui: &mut egui::Ui,
    value: &mut rot_scene::game_ui::UiLayout,
) {
    use rot_scene::game_ui::{UiChildAlign, UiLayout, UiLayoutDirection};
    selection(
        ui,
        Text::UiLayoutDirection,
        &mut value.direction,
        &[
            (UiLayoutDirection::Vertical, Text::UiLayoutVertical),
            (UiLayoutDirection::Horizontal, Text::UiLayoutHorizontal),
            (UiLayoutDirection::Grid, Text::UiLayoutGrid),
        ],
    );
    let grid = value.direction == UiLayoutDirection::Grid;
    if grid {
        number(
            ui,
            Text::UiLayoutColumns,
            &mut value.columns,
            1.0,
            1..=UiLayout::MAX_COLUMNS,
        );
        for (label, side) in [Text::UiLayoutCellWidth, Text::UiLayoutCellHeight]
            .into_iter()
            .zip(&mut value.cell_size)
        {
            number(ui, label, side, 1.0, 1.0..=UiLayout::LIMIT);
        }
    }
    number(
        ui,
        Text::UiLayoutSpacing,
        &mut value.spacing,
        1.0,
        -UiLayout::LIMIT..=UiLayout::LIMIT,
    );
    for (label, side) in [
        Text::UiLayoutPaddingLeft,
        Text::UiLayoutPaddingTop,
        Text::UiLayoutPaddingRight,
        Text::UiLayoutPaddingBottom,
    ]
    .into_iter()
    .zip(&mut value.padding)
    {
        number(ui, label, side, 1.0, 0.0..=UiLayout::LIMIT);
    }
    if crate::ui_kit::checkbox_row(ui, &mut value.scroll, Text::UiLayoutScroll.plain())
        .on_hover_text(Text::UiLayoutScrollHelp.plain())
        .changed()
    {
        component_field::note(ui, Text::UiLayoutScroll);
    }
    if value.scroll_bar_covers_children() {
        let warning = if value.horizontal() {
            Text::UiLayoutBarCoversBottom
        } else {
            Text::UiLayoutBarCoversRight
        };
        ui.horizontal_top(|ui| {
            ui.colored_label(ui.visuals().warn_fg_color, "⚠");
            ui.colored_label(ui.visuals().warn_fg_color, warning.plain());
        });
    }
    // Every grid cell is the same size, so there is nothing to align.
    if !grid {
        selection(
            ui,
            Text::UiLayoutChildAlign,
            &mut value.child_align,
            &[
                (UiChildAlign::Stretch, Text::UiLayoutStretch),
                (UiChildAlign::Start, Text::UiLayoutStart),
                (UiChildAlign::Center, Text::UiLayoutCenter),
                (UiChildAlign::End, Text::UiLayoutEnd),
            ],
        );
    }
}

pub(in crate::scene_editor) fn input_fields(ui: &mut egui::Ui, value: &mut UiInputField) {
    if crate::ui_kit::checkbox_row(ui, &mut value.interactable, Text::UiInteractable.plain())
        .changed()
    {
        component_field::note(ui, Text::UiInteractable);
    }
    let old_content = value.content_type;
    selection_with_hint(
        ui,
        Text::UiInputContentType,
        &mut value.content_type,
        &[
            (UiInputContentType::Standard, Text::UiInputStandard),
            (UiInputContentType::Password, Text::UiInputPassword),
        ],
        Text::UiInputContentTypeHint,
    );
    let password = value.content_type == UiInputContentType::Password;
    if value.content_type != old_content {
        if password {
            value.line_type = UiInputLineType::SingleLine;
        }
        component_field::note(ui, Text::UiInputContentType);
    }
    let old_line = value.line_type;
    ui.add_enabled_ui(!password, |ui| {
        selection_with_hint(
            ui,
            Text::UiInputLineType,
            &mut value.line_type,
            &[
                (UiInputLineType::SingleLine, Text::UiInputSingleLine),
                (
                    UiInputLineType::MultiLineSubmit,
                    Text::UiInputMultiLineSubmit,
                ),
                (
                    UiInputLineType::MultiLineNewline,
                    Text::UiInputMultiLineNewline,
                ),
            ],
            if password {
                Text::UiInputPasswordLineHint
            } else {
                Text::UiInputLineTypeHint
            },
        );
    });
    if value.line_type != old_line {
        component_field::note(ui, Text::UiInputLineType);
    }

    let multiline = value.allows_newlines();
    for (label, text, limit, multiline, masked) in [
        (
            Text::UiFieldValue,
            &mut value.text,
            value.max_length as usize,
            multiline,
            password,
        ),
        (
            Text::UiPlaceholder,
            &mut value.placeholder,
            UiInputField::MAX_PLACEHOLDER_LENGTH,
            false,
            false,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, label_id| {
            let id = ui.next_auto_id();
            let width = ui.available_width();
            let font = if masked {
                egui::FontSelection::Default
            } else {
                component_text_preview::field_font(ui, text, false)
            };
            let response = if multiline {
                component_field::multiline_text(ui, id, text, |field| {
                    field
                        .font(font)
                        .char_limit(limit)
                        .desired_width(width)
                        .desired_rows(3)
                })
            } else {
                component_field::text_with_id(ui, id, text, |field| {
                    field
                        .font(font)
                        .char_limit(limit)
                        .desired_width(width)
                        .password(masked)
                })
            };
            #[cfg(test)]
            component_field::remember_test_field(ui, label, response.id);
            response.labelled_by(label_id).on_hover_text(if multiline {
                Text::UiInputMultilineHint.plain()
            } else {
                label.plain()
            });
        });
        if !masked {
            component_text_preview::typed(ui, text, &value.font);
        }
    }
    number(
        ui,
        Text::UiMaxLength,
        &mut value.max_length,
        1.0,
        1..=UiInputField::MAX_LENGTH,
    );
    // Keep any text repair with the setting that caused it in the same edit.
    if !value.accepts(&value.text) {
        value.text = value.typed("", &value.text);
    }
    number(
        ui,
        Text::UiFontSize,
        &mut value.font_size,
        1.0,
        1.0..=1024.0,
    );
    font_field(ui, &mut value.font);
    for (label, tint) in [
        (Text::UiTextColor, &mut value.text_color),
        (Text::UiPlaceholderColor, &mut value.placeholder_color),
        (Text::UiNormalTint, &mut value.normal),
        (Text::UiHighlightedTint, &mut value.highlighted),
        (Text::UiPressedTint, &mut value.pressed),
        (Text::UiDisabledTint, &mut value.disabled),
    ] {
        color(ui, label, tint);
    }
}

/// A Dropdown: Interactable, its options with their keys, the chosen one,
/// and how it draws.
pub(in crate::scene_editor) fn dropdown_fields(ui: &mut egui::Ui, value: &mut UiDropdown) {
    if crate::ui_kit::checkbox_row(ui, &mut value.interactable, Text::UiInteractable.plain())
        .changed()
    {
        component_field::note(ui, Text::UiInteractable);
    }
    let count = value.options.len();
    let mut remove = None;
    for (index, option) in value.options.iter_mut().enumerate() {
        let title = Text::UiOptionNumber
            .plain()
            .replace("{n}", &(index + 1).to_string());
        ui_kit::property_row_with_label(ui, &title, |ui, label| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let response = ui
                    .add(egui::Button::new("\u{00d7}").small())
                    .on_hover_text(Text::UiRemoveOption.plain());
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::Role::Button,
                        true,
                        Text::UiRemoveOption.plain(),
                    )
                });
                if response.clicked() {
                    remove = Some(index);
                }
                let width = ui.available_width();
                let id = ui.make_persistent_id(("dropdown-option", index));
                #[cfg(test)]
                if index == 0 {
                    component_field::remember_test_field(ui, Text::UiOptionNumber, id);
                }
                let font = component_text_preview::field_font(ui, &option.text, false);
                component_field::text_with_id(ui, id, &mut option.text, |edit| {
                    edit.font(font)
                        .char_limit(UiDropdownOption::MAX_CHARS)
                        .desired_width(width)
                })
                .labelled_by(label);
            });
        });
        component_text_preview::show(ui, &option.text, "");
        let key = Text::UiOptionKey
            .plain()
            .replace("{n}", &(index + 1).to_string());
        ui_kit::property_row_with_label(ui, &key, |ui, label| {
            let width = ui.available_width();
            let id = ui.make_persistent_id(("dropdown-option-key", index));
            component_field::text_with_id(ui, id, &mut option.key, |edit| {
                edit.char_limit(rot_scene::game_ui::MAX_UI_KEY_BYTES)
                    .desired_width(width)
            })
            .labelled_by(label)
            .on_hover_text(Text::UiLocalizationKeyHint.plain());
        });
    }
    if let Some(index) = remove {
        value.options.remove(index);
        component_field::note(ui, Text::UiRemoveOption);
    }
    if ui
        .add_enabled(
            count < UiDropdown::MAX_OPTIONS,
            egui::Button::new(Text::UiAddOption.plain()),
        )
        .on_disabled_hover_text(Text::UiOptionsFull.plain())
        .clicked()
    {
        value.options.push(UiDropdownOption {
            text: Text::UiOptionNumber
                .plain()
                .replace("{n}", &(value.options.len() + 1).to_string()),
            key: String::new(),
        });
        component_field::note(ui, Text::UiAddOption);
    }
    let last = value.options.len().saturating_sub(1) as u32;
    value.value = value.value.min(last);
    ui_kit::property_row_with_label(ui, Text::UiDropdownValue.plain(), |ui, label_id| {
        let focus = ComboFocus::capture(ui, "ui-dropdown-value");
        let caption = value
            .options
            .get(value.value as usize)
            .map_or("", |option| option.text.as_str())
            .to_owned();
        let mut chosen = false;
        let response = egui::ComboBox::from_id_salt("ui-dropdown-value")
            .width(ui.available_width())
            .truncate()
            .selected_text(caption)
            .show_ui(ui, |ui| {
                for (index, option) in value.options.iter().enumerate() {
                    if ui
                        .selectable_label(value.value as usize == index, &option.text)
                        .clicked()
                    {
                        value.value = index as u32;
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(Text::UiDropdownValue.plain());
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, Text::UiDropdownValue);
        }
    });
    number(
        ui,
        Text::UiFontSize,
        &mut value.font_size,
        1.0,
        1.0..=1024.0,
    );
    color(ui, Text::UiTextColor, &mut value.text_color);
    color(ui, Text::UiListColor, &mut value.list_color);
    color(ui, Text::UiHighlightColor, &mut value.highlight_color);
    for (label, tint) in [
        (Text::UiNormalTint, &mut value.normal),
        (Text::UiHighlightedTint, &mut value.highlighted),
        (Text::UiPressedTint, &mut value.pressed),
        (Text::UiDisabledTint, &mut value.disabled),
    ] {
        color(ui, label, tint);
    }
}

pub(in crate::scene_editor) fn toggle_fields(ui: &mut egui::Ui, value: &mut UiToggle) {
    for (label, field) in [
        (Text::UiInteractable, &mut value.interactable),
        (Text::UiIsOn, &mut value.is_on),
    ] {
        if crate::ui_kit::checkbox_row(ui, field, label.plain()).changed() {
            component_field::note(ui, label);
        }
    }
    ui_kit::property_row_with_label(ui, Text::UiToggleGroup.plain(), |ui, row| {
        let width = ui.available_width();
        component_field::text(ui, &mut value.group, |edit| {
            edit.char_limit(UiToggle::MAX_GROUP_BYTES)
                .desired_width(width)
        })
        .labelled_by(row)
        .on_hover_text(Text::UiToggleGroupHint.plain());
    });
    value.group = value.group.trim().to_owned();
    for (label, tint) in [
        (Text::UiCheckColor, &mut value.check_color),
        (Text::UiNormalTint, &mut value.normal),
        (Text::UiHighlightedTint, &mut value.highlighted),
        (Text::UiPressedTint, &mut value.pressed),
        (Text::UiDisabledTint, &mut value.disabled),
    ] {
        color(ui, label, tint);
    }
}

pub(in crate::scene_editor) fn slider_fields(ui: &mut egui::Ui, value: &mut UiSlider) {
    if crate::ui_kit::checkbox_row(ui, &mut value.interactable, Text::UiInteractable.plain())
        .changed()
    {
        component_field::note(ui, Text::UiInteractable);
    }
    let limit = UiSlider::LIMIT;
    let before = (value.min_value, value.max_value);
    number(
        ui,
        Text::UiMinValue,
        &mut value.min_value,
        0.01,
        -limit..=limit,
    );
    number(
        ui,
        Text::UiMaxValue,
        &mut value.max_value,
        0.01,
        -limit..=limit,
    );
    // Keep the range open as either end is edited, as Unity does.
    if value.max_value <= value.min_value {
        if value.min_value != before.0 {
            value.max_value = value.min_value + 1.0;
        } else {
            value.min_value = value.max_value - 1.0;
        }
    }
    number(
        ui,
        Text::UiValue,
        &mut value.value,
        0.01,
        value.min_value..=value.max_value,
    );
    if crate::ui_kit::checkbox_row(ui, &mut value.whole_numbers, Text::UiWholeNumbers.plain())
        .changed()
    {
        component_field::note(ui, Text::UiWholeNumbers);
    }
    value.value = value.clamp(value.value);
    selection(
        ui,
        Text::UiDirection,
        &mut value.direction,
        &[
            (UiFillDirection::Left, Text::UiLeft),
            (UiFillDirection::Right, Text::UiRight),
            (UiFillDirection::Up, Text::UiUp),
            (UiFillDirection::Down, Text::UiDown),
        ],
    );
    for (label, tint) in [
        (Text::UiFillColor, &mut value.fill_color),
        (Text::UiHandleColor, &mut value.handle_color),
        (Text::UiNormalTint, &mut value.normal),
        (Text::UiHighlightedTint, &mut value.highlighted),
        (Text::UiPressedTint, &mut value.pressed),
        (Text::UiDisabledTint, &mut value.disabled),
    ] {
        color(ui, label, tint);
    }
}

pub(in crate::scene_editor) fn sprite_fields(
    ui: &mut egui::Ui,
    value: &mut rot_scene::sprite::SpriteRenderer,
    assets: Option<&AssetStore>,
    layers: &rot_scene::sorting_layers::SortingLayers,
) {
    texture_field(ui, &mut value.texture, assets, false);
    color(ui, Text::UiColor, &mut value.color);
    // Cut frames take their size from their pixels and Pixels Per Unit.
    if value.frames.is_empty() {
        let limit = rot_scene::sprite::SpriteRenderer::MAX_SIZE;
        let [width, height] = &mut value.size;
        for (label, side) in [(Text::UiWidth, width), (Text::UiHeight, height)] {
            number(ui, label, side, 0.05, 0.01..=limit);
        }
    }
    for (label, flip) in [
        (Text::SpriteFlipX, &mut value.flip_x),
        (Text::SpriteFlipY, &mut value.flip_y),
    ] {
        if crate::ui_kit::checkbox_row(ui, flip, label.plain()).changed() {
            component_field::note(ui, label);
        }
    }
    super::component_light_2d::lit_field(ui, &mut value.lit);
    super::component_sprite::frame_fields(ui, value, assets);
    sprite_sheet_fields(ui, value, layers);
    super::component_sprite::clip_fields(ui, value);
}

/// Grid sheet, Sorting Order and Animation rows, kept valid as they change.
fn sprite_sheet_fields(
    ui: &mut egui::Ui,
    value: &mut rot_scene::sprite::SpriteRenderer,
    layers: &rot_scene::sorting_layers::SortingLayers,
) {
    use rot_scene::sprite::{SpriteAnimation, SpriteRenderer};
    // The grid counts frames only until the sheet is cut.
    if value.frames.is_empty() {
        let cells = value.frame_count();
        let grid = 1..=SpriteRenderer::MAX_CELLS;
        number(
            ui,
            Text::SpriteColumns,
            &mut value.columns,
            0.05,
            grid.clone(),
        );
        number(ui, Text::SpriteRows, &mut value.rows, 0.05, grid);
        if value.frame_count() != cells {
            super::component_sprite::fit_to_frames(value);
        }
    }
    let last_cell = value.frame_count() - 1;
    value.frame = value.frame.min(last_cell);
    number(ui, Text::SpriteFrame, &mut value.frame, 0.05, 0..=last_cell);
    crate::scene_editor::component_workspace::component_sorting_layers::sorting_layer_field(
        ui,
        &mut value.sorting_layer,
        layers,
    );
    let order = SpriteRenderer::SORTING_ORDER;
    number(
        ui,
        Text::SpriteSortingOrder,
        &mut value.sorting_order,
        0.05,
        order,
    );
    let mut animated = value.animation.is_some();
    if crate::ui_kit::checkbox_row(ui, &mut animated, Text::SpriteAnimation.plain()).changed() {
        value.animation = animated.then(SpriteAnimation::default);
        component_field::note(ui, Text::SpriteAnimation);
    }
    let Some(animation) = &mut value.animation else {
        return;
    };
    let fps = SpriteAnimation::FPS;
    number(ui, Text::SpriteFps, &mut animation.fps, 0.1, fps);
    // An unset Last Frame plays to the end of the sheet; showing it as that
    // cell keeps it a plain number, and choosing the end unsets it again.
    let shown = animation.last.unwrap_or(last_cell).min(last_cell);
    if animation.last.is_some_and(|last| last > last_cell) {
        animation.last = Some(shown);
    }
    animation.first = animation.first.min(shown);
    number(
        ui,
        Text::SpriteFirstFrame,
        &mut animation.first,
        0.05,
        0..=last_cell,
    );
    let mut last = shown;
    number(ui, Text::SpriteLastFrame, &mut last, 0.05, 0..=last_cell);
    if last != shown {
        animation.last = (last != last_cell).then_some(last);
    }
    if animation.first > animation.last.unwrap_or(last_cell) {
        animation.last = Some(animation.first);
    }
    for (label, flag) in [
        (Text::SpriteLoop, &mut animation.looping),
        (Text::SpritePlayOnStart, &mut animation.play_on_start),
    ] {
        if crate::ui_kit::checkbox_row(ui, flag, label.plain()).changed() {
            component_field::note(ui, label);
        }
    }
}

fn image_values(ui: &mut egui::Ui, value: &mut UiImage) {
    color(ui, Text::UiColor, &mut value.color);
    number(ui, Text::UiFill, &mut value.fill, 0.01, 0.0..=1.0);
    selection(
        ui,
        Text::UiFillDirection,
        &mut value.fill_direction,
        &[
            (UiFillDirection::Left, Text::UiLeft),
            (UiFillDirection::Right, Text::UiRight),
            (UiFillDirection::Up, Text::UiUp),
            (UiFillDirection::Down, Text::UiDown),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_popup_distinguishes_keyboard_focus_from_selection() {
        let ctx = egui::Context::default();
        let mut anchors = [[0.5; 2]; 2];
        let mut frame = |key: Option<egui::Key>| {
            let events = key.map_or_else(Vec::new, |key| {
                [true, false]
                    .into_iter()
                    .map(|pressed| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect()
            });
            let mut output = ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    events,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(500.0, 500.0),
                    )),
                    ..Default::default()
                },
                |ui| anchor_grid(ui, &mut anchors),
            );
            output.textures_delta.clear();
            output
        };
        frame(None);
        let trigger = component_field::test_field(&ctx, Text::UiAnchors).unwrap();
        ctx.memory_mut(|memory| memory.request_focus(trigger));
        frame(Some(egui::Key::Enter));
        frame(None);
        assert!(egui::ComboBox::is_open(&ctx, trigger));
        let bottom_right = component_field::test_field(&ctx, Text::UiAnchorBottomRight).unwrap();
        for _ in 0..20 {
            frame(Some(egui::Key::Tab));
            if ctx.memory(|memory| memory.has_focus(bottom_right)) {
                break;
            }
        }
        assert!(ctx.memory(|memory| memory.has_focus(bottom_right)));
        let visible = ctx.read_response(bottom_right).unwrap().rect;
        let output = frame(None);
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape,
            egui::Shape::Rect(rect) if rect.rect == visible && rect.stroke.width == 2.0
        )));
        frame(Some(egui::Key::Enter));
        assert_eq!(anchors, [[1.0, 0.0]; 2]);
    }

    #[test]
    fn sprite_sheet_rows_leave_a_valid_sprite_untouched_and_mend_an_invalid_one() {
        use rot_scene::sprite::{SpriteAnimation, SpriteRenderer};
        let ctx = egui::Context::default();
        let show = |sprite: &mut SpriteRenderer| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                sprite_sheet_fields(ui, sprite, &Default::default())
            });
            output.textures_delta.clear();
        };
        let authored = SpriteRenderer {
            columns: 4,
            rows: 2,
            frame: 7,
            animation: Some(SpriteAnimation {
                first: 2,
                last: Some(7),
                ..SpriteAnimation::default()
            }),
            ..SpriteRenderer::default()
        };
        let mut sprite = authored.clone();
        show(&mut sprite);
        assert_eq!(sprite, authored, "showing the rows is not an edit");
        // Fewer columns leave the frame and the run inside the sheet.
        sprite.columns = 2;
        show(&mut sprite);
        assert_eq!(sprite.frame, 3);
        let animation = sprite.animation.as_ref().unwrap();
        assert_eq!((animation.first, animation.last), (2, Some(3)));
        sprite.validate("s").unwrap();
    }

    #[test]
    fn a_scrolling_layout_warns_when_its_bar_would_cover_the_children() {
        use rot_scene::game_ui::{UiLayout, UiLayoutDirection};
        fn texts(shape: &egui::Shape, out: &mut String) {
            match shape {
                egui::Shape::Text(text) => {
                    out.push_str(text.galley.text());
                    out.push('\n');
                }
                egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| texts(shape, out)),
                _ => {}
            }
        }
        let ctx = egui::Context::default();
        let shown = |layout: &mut UiLayout| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| layout_fields(ui, layout));
            output.textures_delta.clear();
            let mut out = String::new();
            for clipped in &output.shapes {
                texts(&clipped.shape, &mut out);
            }
            out
        };
        let mut layout = UiLayout {
            scroll: true,
            padding: [10.0, 10.0, 4.0, 10.0],
            ..UiLayout::default()
        };
        let text = shown(&mut layout);
        assert!(text.contains("set Padding Right to 6 or more"), "{text}");
        layout.padding[2] = 6.0;
        let text = shown(&mut layout);
        assert!(!text.contains("Padding to 6"), "{text}");
        // A row's bar runs along the bottom.
        layout.direction = UiLayoutDirection::Horizontal;
        layout.padding[3] = 5.0;
        let text = shown(&mut layout);
        assert!(text.contains("set Padding Bottom to 6 or more"), "{text}");
        // Without Scroll there is no bar.
        layout.scroll = false;
        let text = shown(&mut layout);
        assert!(!text.contains("Padding to 6"), "{text}");
    }

    #[test]
    fn edge_presets_keep_new_elements_inside_and_stretch_one_axis() {
        let mut rect = UiRect::default();
        apply_preset(&mut rect, [[0.0, 1.0]; 2]);
        assert_eq!(rect.offset_min, [0.0, -60.0]);
        assert_eq!(rect.offset_max, [200.0, 0.0]);

        apply_preset(&mut rect, [[0.0, 1.0], [1.0, 1.0]]);
        assert_eq!(rect.offset_min, [0.0, -60.0]);
        assert_eq!(rect.offset_max, [0.0, 0.0]);
    }
}

#[cfg(test)]
#[path = "component_game_ui_mcp_tests.rs"]
mod mcp_tests;

#[cfg(test)]
#[path = "component_game_ui_fit_tests.rs"]
mod fit_tests;

#[cfg(test)]
#[path = "component_game_ui_follow_tests.rs"]
mod follow_tests;

#[cfg(test)]
#[path = "component_game_ui_input_inspector_tests.rs"]
mod input_inspector_tests;
