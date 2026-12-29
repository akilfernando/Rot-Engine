//! Inspector rows for a Path Mesh, and the notes on what is missing for it.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ObjectNode};
use rot_scene::path_mesh::{MadeMesh, PathMesh};

/// What stands beside a Path Mesh on its object.
#[derive(Clone, Copy, Default)]
pub(super) struct Beside<'a> {
    has_mesh: bool,
    has_path: bool,
    has_renderer: bool,
    /// The mesh last made for it.
    made: Option<&'a MadeMesh>,
}

impl<'a> Beside<'a> {
    pub(super) fn of(object: &ObjectNode, made: Option<&'a MadeMesh>) -> Self {
        let has = |wanted: fn(&Component) -> bool| {
            object
                .components
                .iter()
                .any(|part| part.enabled && wanted(&part.kind))
        };
        Self {
            has_mesh: has(|kind| matches!(kind, Component::PathMesh(_))),
            has_path: has(|kind| matches!(kind, Component::Path(_))),
            has_renderer: has(|kind| matches!(kind, Component::MeshRenderer { .. })),
            made,
        }
    }

    /// Whether a Mesh Collider on the object has a mesh to use.
    pub(super) fn solid(self) -> bool {
        self.has_mesh && self.has_path
    }
}

pub(super) fn fields(ui: &mut egui::Ui, mesh: &mut PathMesh, enabled: bool, beside: Beside<'_>) {
    numbers(ui, mesh);
    if !enabled {
        return;
    }
    let made = beside.made.filter(|made| !made.is_empty());
    for (shown, note) in [
        (!beside.has_path, Text::PathMeshNeedsPath),
        (!beside.has_renderer, Text::PathMeshNeedsRenderer),
        (
            mesh.follow_ground && made.is_some_and(|made| !made.on_ground),
            Text::PathMeshNoGround,
        ),
        (made.is_some_and(|made| made.coarse), Text::PathMeshCoarse),
    ] {
        if shown {
            ui.colored_label(ui.visuals().warn_fg_color, note.plain());
        }
    }
}

/// The settings alone, which Play can change too.
pub(super) fn numbers(ui: &mut egui::Ui, mesh: &mut PathMesh) {
    for (label, tip, value, speed, range) in [
        (
            Text::PathMeshWidth,
            Text::PathMeshWidthHint,
            &mut mesh.width,
            0.05,
            PathMesh::MIN_WIDTH..=PathMesh::MAX_WIDTH,
        ),
        (
            Text::PathMeshThickness,
            Text::PathMeshThicknessHint,
            &mut mesh.thickness,
            0.01,
            0.0..=PathMesh::MAX_THICKNESS,
        ),
        (
            Text::PathMeshUvLength,
            Text::PathMeshUvLengthHint,
            &mut mesh.uv_length,
            0.05,
            PathMesh::MIN_UV_LENGTH..=PathMesh::MAX_UV_LENGTH,
        ),
    ] {
        metres(ui, label, tip, value, speed, range);
    }
    let (label, tip) = (Text::PathMeshFollowGround, Text::PathMeshFollowGroundHint);
    ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            let response = ui
                .checkbox(&mut mesh.follow_ground, "")
                .labelled_by(id)
                .on_hover_text(tip.plain());
            #[cfg(test)]
            component_field::remember_test_field(ui, label, response.id);
            if response.changed() {
                component_field::note(ui, label);
            }
        });
    });
    metres(
        ui,
        Text::PathMeshHeightOffset,
        Text::PathMeshHeightOffsetHint,
        &mut mesh.height_offset,
        0.01,
        -PathMesh::MAX_OFFSET..=PathMesh::MAX_OFFSET,
    );
}

fn metres(
    ui: &mut egui::Ui,
    label: Text,
    tip: Text,
    value: &mut f32,
    speed: f64,
    range: std::ops::RangeInclusive<f32>,
) {
    ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number_with_suffix(ui, value, label, speed, range, " m")
                .labelled_by(id)
                .on_hover_text(tip.plain());
        });
    });
}
