//! World Parts in the editor: the Inspector rows, and the box and distances
//! of each part in the Scene view. A part's scene is opened beside the active
//! one from its rows; Play then takes it as it is shown.
use super::component_declared_properties::{reference_field, ReferenceKind, References, Reveal};
use crate::scene_editor::{component_field, lighting_viewport};
use crate::{strings::Text, ui_kit};
use eframe::egui;
use glam::{DMat4, DVec3};
use rot_scene::component_scene::Component;
use rot_scene::world_part::{WorldPart, MAX_WORLD_PART_REACH};

/// A row that names a scene or an object.
fn reference(
    ui: &mut egui::Ui,
    (label, tip): (Text, Text),
    kind: ReferenceKind,
    value: &mut Option<String>,
    references: &References<'_>,
    reveal: &mut Option<Reveal>,
) {
    let (chosen, shown, _) = ui_kit::with_row_tip(ui, Some(tip.plain()), |ui| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
            let name = (label.plain(), row);
            ui.push_id(label.plain(), |ui| {
                reference_field(ui, name, kind, value.as_deref(), references, false)
            })
            .inner
        })
    });
    if let Some(chosen) = chosen {
        *value = chosen;
        component_field::note(ui, label);
    }
    *reveal = shown.or(reveal.take());
}

/// What the rows ask of the editor.
#[derive(Default)]
pub(in crate::scene_editor) struct Asked {
    /// The scene file to show beside this scene.
    pub(in crate::scene_editor) open: Option<String>,
    pub(in crate::scene_editor) reveal: Option<Reveal>,
}

/// Draw the rows. The draft changes in place; each change is one edit.
pub(in crate::scene_editor) fn fields(
    ui: &mut egui::Ui,
    part: &mut WorldPart,
    references: &References<'_>,
) -> Asked {
    use crate::scene_editor::component_inspector::vector;
    let mut asked = Asked::default();
    reference(
        ui,
        (Text::WorldPartScene, Text::WorldPartSceneTip),
        ReferenceKind::Scene,
        &mut part.scene,
        references,
        &mut asked.reveal,
    );
    let open = ui
        .add_enabled(
            part.scene.is_some(),
            egui::Button::new(Text::OpenBeside.plain()),
        )
        .on_hover_text(Text::WorldPartOpenTip.plain());
    crate::editor_theme::paint_focus_ring(ui, &open);
    #[cfg(test)]
    component_field::remember_test_field(ui, Text::OpenBeside, open.id);
    let reach = MAX_WORLD_PART_REACH;
    vector(
        ui,
        Text::ComponentCenter,
        &mut part.center,
        0.5,
        -reach..=reach,
    );
    vector(ui, Text::ComponentSize, &mut part.size, 0.5, 0.01..=reach);
    let mut distance = |label: Text, tip: Text, value: &mut f32, least: f32| {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, row| {
            component_field::number(ui, value, label, 0.5, least..=reach)
                .labelled_by(row)
                .on_hover_text(tip.plain());
        });
    };
    // The gap between the two stays when the first is pushed past it.
    let gap = part.unload_distance - part.load_distance;
    distance(
        Text::WorldPartLoad,
        Text::WorldPartLoadTip,
        &mut part.load_distance,
        0.0,
    );
    if part.load_distance >= part.unload_distance {
        part.unload_distance = (part.load_distance + gap).min(reach);
        part.load_distance = part.load_distance.min(part.unload_distance - 1.0);
    }
    let least = part.load_distance;
    distance(
        Text::WorldPartUnload,
        Text::WorldPartUnloadTip,
        &mut part.unload_distance,
        least + 0.5,
    );
    reference(
        ui,
        (Text::WorldPartFrom, Text::WorldPartFromTip),
        ReferenceKind::Object,
        &mut part.from,
        references,
        &mut asked.reveal,
    );
    ui.weak(Text::WorldPartPlayOnly.plain());
    if open.clicked() {
        asked.open.clone_from(&part.scene);
    }
    asked
}

/// The box of a part as its middle, its three directions and half its size
/// along each, in the world.
fn placed_box(world: DMat4, part: &WorldPart) -> (DVec3, [DVec3; 3], DVec3) {
    let center = DVec3::from_array(part.center.map(f64::from));
    let half = DVec3::from_array(part.size.map(f64::from)) * 0.5;
    let axes = [world.x_axis, world.y_axis, world.z_axis].map(|axis| axis.truncate());
    let length = DVec3::from_array(axes.map(DVec3::length));
    (
        world.transform_point3(center),
        axes.map(DVec3::normalize_or_zero),
        half * length,
    )
}

/// The line `distance` away from the sides of the box at half its height, as
/// a closed run of points.
fn ring(world: DMat4, part: &WorldPart, distance: f64) -> Vec<DVec3> {
    const STEPS: u32 = 8;
    let (middle, [x, _, z], half) = placed_box(world, part);
    let corners = [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)];
    let mut points = Vec::new();
    for (turn, (right, front)) in corners.into_iter().enumerate() {
        let corner = middle + x * right * half.x + z * front * half.z;
        for step in 0..=STEPS {
            let part = turn as f64 + f64::from(step) / f64::from(STEPS);
            let (sin, cos) = (part * std::f64::consts::FRAC_PI_2).sin_cos();
            points.push(corner + (x * cos + z * sin) * distance);
        }
    }
    points.push(points[0]);
    points
}

/// The twelve edges of the box.
fn edges(world: DMat4, part: &WorldPart) -> Vec<[DVec3; 2]> {
    let (middle, axes, half) = placed_box(world, part);
    let corner = |index: u8| {
        (0..3).fold(middle, |at, axis| {
            let side = if index & (1 << axis) == 0 { -1.0 } else { 1.0 };
            at + axes[axis] * half[axis] * side
        })
    };
    (0..8u8)
        .flat_map(|from| {
            [1, 2, 4]
                .into_iter()
                .filter(move |bit| from & bit == 0)
                .map(move |bit| [from, from | bit])
        })
        .map(|ends| ends.map(corner))
        .collect()
}

/// Draw a part's box with the name of its scene and, while its object is
/// selected, where the scene comes and where it leaves.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw(
    painter: &egui::Painter,
    rect: egui::Rect,
    vp: transform_gizmo_egui::math::DMat4,
    world: [f64; 16],
    part: &WorldPart,
    name: &str,
    selected: bool,
    color: egui::Color32,
) {
    let world = DMat4::from_cols_array(&world);
    let gizmo = |point: DVec3| transform_gizmo_egui::math::DVec3::from_array(point.to_array());
    let line = |from: DVec3, to: DVec3, stroke: egui::Stroke| {
        if let Some(points) = lighting_viewport::segment(rect, vp, gizmo(from), gizmo(to)) {
            painter.line_segment(points, stroke);
        }
    };
    for [from, to] in edges(world, part) {
        line(from, to, egui::Stroke::new(1.0, color));
    }
    if selected {
        for (distance, color) in [
            (part.load_distance, color),
            (part.unload_distance, color.gamma_multiply(0.55)),
        ] {
            let points = ring(world, part, f64::from(distance));
            for ends in points.windows(2) {
                line(ends[0], ends[1], egui::Stroke::new(1.0, color));
            }
        }
    }
    let (middle, axes, half) = placed_box(world, part);
    let top = middle + axes[1] * half.y;
    if let Some((at, _)) = lighting_viewport::project(rect, vp, gizmo(top)) {
        painter.text(
            at,
            egui::Align2::CENTER_BOTTOM,
            name.strip_suffix(".scene.json").unwrap_or(name),
            egui::FontId::proportional(11.0),
            color,
        );
    }
}

impl super::ComponentWorkspace {
    /// The view that fits the boxes of the World Parts among `ids`, whose
    /// objects draw nothing themselves.
    pub(super) fn framed_world_parts(
        &self,
        ids: &std::collections::HashSet<&str>,
        aspect: f32,
        direction: Option<rot_render::ViewPreset>,
    ) -> Option<rot_render::CameraState> {
        let objects = self.session.scene().objects.iter().enumerate();
        let corners = objects
            .filter(|(_, object)| ids.contains(object.id.as_str()))
            .filter_map(|(index, object)| Some((self.preview_world.get(index)?, object)))
            .flat_map(|(world, object)| {
                let parts = object.components.iter().filter(|part| part.enabled);
                parts.filter_map(move |part| match &part.kind {
                    Component::WorldPart(part) => Some(edges(*world, part)),
                    _ => None,
                })
            })
            .flatten()
            .flatten();
        let current = self.view.navigation.camera;
        rot_render::component_preview::framed_camera_around(corners, aspect, current, direction)
    }

    /// Show a World Part's scene beside the active one.
    pub(super) fn open_part_beside(&mut self, file: &str) {
        let path = self.path.with_file_name(file);
        let opened = rot_scene::component_scene::ComponentSession::open(&path)
            .map_err(|error| error.to_string())
            .and_then(|session| self.open_beside(path, session));
        if let Err(error) = opened {
            self.error = Some(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rings_are_as_far_from_the_box_as_the_game_measures() {
        let part = WorldPart {
            center: [3.0, 0.0, -2.0],
            size: [10.0, 4.0, 20.0],
            ..WorldPart::default()
        };
        let world = DMat4::from_scale_rotation_translation(
            DVec3::new(2.0, 1.0, 0.5),
            glam::DQuat::from_rotation_y(0.7),
            DVec3::new(40.0, 5.0, -8.0),
        );
        for distance in [25.0, 60.0] {
            for point in ring(world, &part, distance) {
                assert!((part.distance(&world, point) - distance).abs() < 1.0e-9);
            }
        }
        for corner in edges(world, &part).into_iter().flatten() {
            assert!(part.distance(&world, corner) < 1.0e-9);
        }
    }

    #[test]
    fn a_part_is_drawn_as_its_named_box_and_when_selected_with_two_rings() {
        let part = WorldPart {
            size: [2.0; 3],
            load_distance: 1.0,
            unload_distance: 2.0,
            ..WorldPart::default()
        };
        let projection = DMat4::perspective_rh(1.0, 1.0, 0.1, 100.0);
        let view = DMat4::look_at_rh(DVec3::new(4.0, 6.0, 9.0), DVec3::ZERO, DVec3::Y);
        let vp = (projection * view).to_cols_array();
        let vp = transform_gizmo_egui::math::DMat4::from_cols_array(&vp);
        let drawn = |selected: bool| {
            let mut output = egui::Context::default().run_ui(egui::RawInput::default(), |ui| {
                let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 400.0));
                let world = DMat4::IDENTITY.to_cols_array();
                let (name, color) = ("yard.scene.json", egui::Color32::WHITE);
                draw(ui.painter(), rect, vp, world, &part, name, selected, color);
            });
            output.textures_delta.clear();
            let (mut lines, mut texts) = (0, Vec::new());
            for shape in output.shapes {
                match shape.shape {
                    egui::Shape::LineSegment { .. } => lines += 1,
                    egui::Shape::Text(text) => texts.push(text.galley.text().to_owned()),
                    _ => {}
                }
            }
            (lines, texts)
        };
        let name = vec!["yard".to_owned()];
        assert_eq!(drawn(false), (12, name.clone()));
        assert_eq!(drawn(true), (12 + 2 * 36, name));
    }
}
