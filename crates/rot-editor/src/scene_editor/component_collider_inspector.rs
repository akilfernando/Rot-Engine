//! Collider authoring fields shared by Inspector selection modes.

use super::{number_field, vector};
use crate::scene_editor::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode, RigidBodyType};
use rot_scene::{ColliderRole, ColliderShape, OneWay};
use std::collections::BTreeMap;

use crate::scene_editor::component_workspace::physics_material_files::physics_material_name;

pub(super) fn attached_body_type(
    draft: &ObjectNode,
    scene: &[ObjectNode],
) -> Option<RigidBodyType> {
    let mut object = Some(draft);
    while let Some(owner) = object {
        if let Some(body) = owner
            .components
            .iter()
            .find_map(|component| match component.kind {
                Component::RigidBody { body_type, .. } if component.enabled => Some(body_type),
                _ => None,
            })
        {
            return Some(body);
        }
        object = owner
            .parent
            .as_ref()
            .and_then(|parent| scene.iter().find(|o| &o.id == parent));
    }
    None
}

pub(super) fn collider_warning(ui: &mut egui::Ui, text: Text) {
    ui.horizontal_top(|ui| {
        ui.colored_label(ui.visuals().warn_fg_color, "⚠");
        ui.colored_label(ui.visuals().warn_fg_color, text.plain());
    });
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::scene_editor) enum ColliderKind {
    Box,
    Sphere,
    Capsule,
    Mesh,
    Polygon,
}

impl ColliderKind {
    pub(in crate::scene_editor) const ALL: [Self; 5] = [
        Self::Box,
        Self::Sphere,
        Self::Capsule,
        Self::Mesh,
        Self::Polygon,
    ];

    pub(in crate::scene_editor) fn of(shape: ColliderShape) -> Self {
        match shape {
            ColliderShape::Box { .. } => Self::Box,
            ColliderShape::Sphere { .. } => Self::Sphere,
            ColliderShape::Capsule { .. } => Self::Capsule,
            ColliderShape::Mesh { .. } => Self::Mesh,
            ColliderShape::Polygon { .. } => Self::Polygon,
        }
    }

    pub(in crate::scene_editor) fn label(self) -> Text {
        match self {
            Self::Box => Text::ComponentBox,
            Self::Sphere => Text::ComponentSphere,
            Self::Capsule => Text::ColliderCapsule,
            Self::Mesh => Text::ColliderMesh,
            Self::Polygon => Text::ColliderPolygon,
        }
    }

    pub(in crate::scene_editor) fn initial_shape(self) -> ColliderShape {
        match self {
            Self::Box => ColliderShape::default(),
            Self::Sphere => ColliderShape::Sphere { radius: 0.5 },
            Self::Capsule => ColliderShape::Capsule {
                radius: 0.5,
                height: 2.0,
            },
            Self::Mesh => ColliderShape::Mesh { convex: false },
            Self::Polygon => ColliderShape::Polygon {
                points: rot_scene::Outline::default(),
                depth: 1.0,
            },
        }
    }
}

/// A Collider's contact values: its own, or a Physics Material file's.
pub(super) struct Surface<'a> {
    pub friction: &'a mut f32,
    pub bounciness: &'a mut f32,
    pub material: &'a mut Option<String>,
    pub files: &'a BTreeMap<String, rot_assets::PhysicsMaterialFile>,
}

pub(super) fn collider_fields(
    ui: &mut egui::Ui,
    role: &mut ColliderRole,
    offset: &mut [f32; 3],
    shape: &mut ColliderShape,
    one_way: &mut Option<OneWay>,
    surface: Surface<'_>,
) -> bool {
    ui_kit::property_row_with_label(ui, Text::ComponentColliderRole.plain(), |ui, label| {
        let original = *role;
        let focus = super::super::combo_focus::ComboFocus::capture(ui, "role");
        let response = egui::ComboBox::from_id_salt("role")
            .width(ui.available_width())
            .truncate()
            .selected_text(
                match role {
                    ColliderRole::Blocker => Text::ComponentBlocker,
                    ColliderRole::Sensor => Text::ComponentSensor,
                }
                .plain(),
            )
            .show_ui(ui, |ui| {
                let blocker = ui
                    .selectable_value(role, ColliderRole::Blocker, Text::ComponentBlocker.plain())
                    .clicked();
                let sensor = ui
                    .selectable_value(role, ColliderRole::Sensor, Text::ComponentSensor.plain())
                    .clicked();
                blocker || sensor
            });
        if *role != original {
            component_field::note(ui, Text::ComponentColliderRole);
        }
        focus.restore(ui, &response.response, response.inner.unwrap_or(false));
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::ColliderRoleTip.plain());
    });
    ui_kit::property_row_with_label(ui, Text::ComponentColliderShape.plain(), |ui, label| {
        let selected = ColliderKind::of(*shape);
        let focus = super::super::combo_focus::ComboFocus::capture(ui, "shape");
        let response = egui::ComboBox::from_id_salt("shape")
            .width(ui.available_width())
            .truncate()
            .selected_text(selected.label().plain())
            .show_ui(ui, |ui| {
                let mut clicked = None;
                for choice in ColliderKind::ALL {
                    if ui
                        .selectable_label(choice == selected, choice.label().plain())
                        .clicked()
                    {
                        clicked = Some(choice);
                    }
                }
                clicked
            });
        let choice = response.inner.flatten();
        focus.restore(ui, &response.response, choice.is_some());
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::ColliderShapeTip.plain());
        if let Some(choice) = choice.filter(|choice| *choice != selected) {
            *shape = choice.initial_shape();
            component_field::note(ui, Text::ComponentColliderShape);
        }
    });
    let mut submit = vector(ui, Text::ComponentCenter, offset, 0.1, -10_000.0..=10_000.0).submit;
    match shape {
        ColliderShape::Sphere { radius } => {
            submit |= number_field(
                ui,
                Text::ComponentRadius,
                radius,
                0.01,
                0.001..=1000.0,
                Text::ColliderRadiusHint,
            );
        }
        ColliderShape::Box { half_extents } => {
            let mut size = half_extents.map(|extent| extent * 2.0);
            submit |= vector(ui, Text::ComponentSize, &mut size, 0.01, 0.002..=2_000.0).submit;
            *half_extents = size.map(|size| size * 0.5);
        }
        ColliderShape::Capsule { radius, height } => {
            submit |= number_field(
                ui,
                Text::ComponentRadius,
                radius,
                0.01,
                0.001..=1000.0,
                Text::ColliderRadiusHint,
            );
            *height = height.max(2.0 * *radius);
            submit |= number_field(
                ui,
                Text::ComponentHeight,
                height,
                0.01,
                (2.0 * *radius)..=2000.0,
                Text::ColliderHeightHint,
            );
        }
        ColliderShape::Mesh { convex } => {
            ui_kit::property_row_with_label(ui, Text::ColliderConvex.plain(), |ui, label| {
                if ui
                    .checkbox(convex, "")
                    .labelled_by(label)
                    .on_hover_text(Text::ColliderConvexHint.plain())
                    .changed()
                {
                    component_field::note(ui, Text::ColliderConvex);
                }
            });
        }
        ColliderShape::Polygon { points, depth } => {
            ui_kit::property_row_with_label(ui, Text::ColliderPoints.plain(), |ui, label| {
                ui.label(points.points().len().to_string())
                    .labelled_by(label)
                    .on_hover_text(Text::ColliderPointsHint.plain());
            });
            submit |= number_field(
                ui,
                Text::ColliderDepth,
                depth,
                0.01,
                0.001..=1000.0,
                Text::ColliderDepthHint,
            );
        }
    }
    if *role == ColliderRole::Blocker {
        one_way_field(ui, one_way);
    }
    submit | surface_fields(ui, surface)
}

fn material_label(
    material: Option<&str>,
    files: &BTreeMap<String, rot_assets::PhysicsMaterialFile>,
) -> String {
    match material {
        None => Text::ColliderMaterialNone.plain().to_owned(),
        Some(id) => files.get(id).map_or_else(
            || Text::ColliderMaterialMissing.plain().to_owned(),
            |file| physics_material_name(&file.source),
        ),
    }
}

/// The Physics Material picker, then Friction and Bounciness. With a file
/// chosen the two rows show disabled and say why.
fn surface_fields(ui: &mut egui::Ui, surface: Surface<'_>) -> bool {
    let Surface {
        friction,
        bounciness,
        material,
        files,
    } = surface;
    let mut chosen = false;
    ui_kit::property_row_with_label(ui, Text::ColliderMaterial.plain(), |ui, label| {
        let focus = super::super::combo_focus::ComboFocus::capture(ui, "physics_material");
        let response = egui::ComboBox::from_id_salt("physics_material")
            .width(ui.available_width())
            .truncate()
            .selected_text(material_label(material.as_deref(), files))
            .show_ui(ui, |ui| {
                let choices = std::iter::once(None).chain(files.keys().map(|id| Some(id.as_str())));
                for choice in choices {
                    let selected = material.as_deref() == choice;
                    if ui
                        .selectable_label(selected, material_label(choice, files))
                        .clicked()
                        && !selected
                    {
                        *material = choice.map(str::to_owned);
                        chosen = true;
                    }
                }
            });
        if chosen {
            component_field::note(ui, Text::ColliderMaterial);
        }
        focus.restore(ui, &response.response, chosen);
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::ColliderMaterialHint.plain());
    });
    if material.as_ref().is_some_and(|id| !files.contains_key(id)) {
        collider_warning(ui, Text::ColliderMaterialMissingWarning);
    }
    if material.is_none() {
        return chosen | collider_material_fields(ui, friction, bounciness);
    }
    // The file's values, shown read-only where the Collider's would be.
    let shown = material
        .as_ref()
        .and_then(|id| files.get(id))
        .and_then(|file| rot_scene::physics_material::PhysicsMaterial::read_json(&file.bytes).ok());
    let (mut shown_friction, mut shown_bounce) =
        shown.map_or((*friction, *bounciness), |m| (m.friction, m.bounciness));
    ui.add_enabled_ui(false, |ui| {
        collider_material_fields(ui, &mut shown_friction, &mut shown_bounce);
    })
    .response
    .on_disabled_hover_text(Text::ColliderSetByMaterial.plain());
    chosen
}

fn one_way_label(side: Option<OneWay>) -> Text {
    match side {
        None => Text::ColliderOneWayOff,
        Some(OneWay::Up) => Text::UiUp,
        Some(OneWay::Down) => Text::UiDown,
        Some(OneWay::Left) => Text::UiLeft,
        Some(OneWay::Right) => Text::UiRight,
    }
}

/// Off, or the side bodies land on.
fn one_way_field(ui: &mut egui::Ui, one_way: &mut Option<OneWay>) {
    ui_kit::property_row_with_label(ui, Text::ColliderOneWay.plain(), |ui, label| {
        let original = *one_way;
        let focus = super::super::combo_focus::ComboFocus::capture(ui, "one_way");
        let response = egui::ComboBox::from_id_salt("one_way")
            .width(ui.available_width())
            .truncate()
            .selected_text(one_way_label(*one_way).plain())
            .show_ui(ui, |ui| {
                let mut clicked = false;
                for side in std::iter::once(None).chain(OneWay::ALL.map(Some)) {
                    clicked |= ui
                        .selectable_value(one_way, side, one_way_label(side).plain())
                        .clicked();
                }
                clicked
            });
        if *one_way != original {
            component_field::note(ui, Text::ColliderOneWay);
        }
        focus.restore(ui, &response.response, response.inner.unwrap_or(false));
        response
            .response
            .labelled_by(label)
            .on_hover_text(Text::ColliderOneWayHint.plain());
    });
}

pub(in crate::scene_editor) fn collider_material_fields(
    ui: &mut egui::Ui,
    friction: &mut f32,
    bounciness: &mut f32,
) -> bool {
    let friction_enter = number_field(
        ui,
        Text::ColliderFriction,
        friction,
        0.01,
        0.0..=1.0,
        Text::ColliderFrictionHint,
    );
    let bounce_enter = number_field(
        ui,
        Text::ColliderBounciness,
        bounciness,
        0.01,
        0.0..=1.0,
        Text::ColliderBouncinessHint,
    );
    friction_enter || bounce_enter
}
