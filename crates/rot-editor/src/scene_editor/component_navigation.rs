//! Inspector fields for navigation components and the selected crossing guide.
use super::component_field;
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::navigation::{NavAgent, NavArea, NavLink, NavObstacle, ObstacleShape};

pub(in crate::scene_editor) fn agent_fields(ui: &mut egui::Ui, value: &mut NavAgent) {
    for (label, field, speed, range) in [
        (
            Text::NavSpeed,
            &mut value.speed,
            0.05,
            0.0..=NavAgent::MAX_SPEED,
        ),
        (
            Text::NavStoppingDistance,
            &mut value.stopping_distance,
            0.01,
            0.0..=1000.0,
        ),
        (Text::ComponentRadius, &mut value.radius, 0.01, 0.05..=100.0),
        (
            Text::ComponentSlopeLimit,
            &mut value.max_slope_degrees,
            0.5,
            0.0..=89.0,
        ),
    ] {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, field, label, speed, range)
                .labelled_by(id)
                .on_hover_text(label.plain());
        });
    }
    crate::ui_kit::checkbox_row(ui, &mut value.avoidance, Text::NavAvoidance.plain())
        .on_hover_text(Text::NavAvoidanceHelp.plain());
}

pub(in crate::scene_editor) fn link_fields(ui: &mut egui::Ui, link: &mut NavLink) {
    use crate::scene_editor::component_inspector::vector;
    vector(
        ui,
        Text::NavLinkStart,
        &mut link.start,
        0.05,
        -f32::MAX..=f32::MAX,
    );
    vector(
        ui,
        Text::NavLinkEnd,
        &mut link.end,
        0.05,
        -f32::MAX..=f32::MAX,
    );
    ui_kit::property_row_with_label(ui, Text::NavLinkArc.plain(), |ui, label| {
        component_field::number(
            ui,
            &mut link.arc_height,
            Text::NavLinkArc,
            0.02,
            0.0..=f32::MAX,
        )
        .labelled_by(label);
    });
    crate::ui_kit::checkbox_row(ui, &mut link.bidirectional, Text::NavLinkBoth.plain())
        .on_hover_text(Text::NavLinkBothHelp.plain());
}

impl super::ComponentWorkspace {
    pub(super) fn draw_selected_link_guides(
        &self,
        ui: &egui::Ui,
        view: &rot_render::ViewportInteraction,
    ) {
        let Some(index) = self.selected_index else {
            return;
        };
        let Some(owner) = self.session.scene().objects.get(index) else {
            return;
        };
        let mut links = owner
            .components
            .iter()
            .filter_map(|component| match &component.kind {
                rot_scene::component_scene::Component::NavLink(link) if component.enabled => {
                    Some(link)
                }
                _ => None,
            })
            .peekable();
        if links.peek().is_none() {
            return;
        }
        let transient = self.transient_worlds(&self.preview_world);
        if let Some(world) = transient
            .get(&index)
            .or_else(|| self.preview_world.get(index))
        {
            for link in links {
                guide(ui, view, link, *world);
            }
        }
    }
}

fn guide(
    ui: &egui::Ui,
    view: &rot_render::ViewportInteraction,
    link: &NavLink,
    owner: glam::DMat4,
) {
    use crate::scene_editor::lighting_viewport::{project, segment, view_projection};
    use transform_gizmo_egui::math::DVec3;
    let Some([start, end]) = link.world_endpoints(owner) else {
        return;
    };
    let (start, end) = (DVec3::from_array(start), DVec3::from_array(end));
    let arc =
        |t: f64| start.lerp(end, t) + DVec3::Y * (4.0 * f64::from(link.arc_height) * t * (1.0 - t));
    let vp = view_projection(view);
    let painter = ui.painter().with_clip_rect(view.rect);
    let color = crate::editor_theme::colors(ui).accent;
    let stroke = egui::Stroke::new(2.0, color);
    let mut previous = start;
    for step in 1..=24 {
        let next = arc(f64::from(step) / 24.0);
        if let Some(points) = segment(view.rect, vp, previous, next) {
            painter.line_segment(points, stroke);
        }
        previous = next;
    }
    for (point, nearby, is_destination) in [
        (start, arc(0.08), link.bidirectional),
        (end, arc(0.92), true),
    ] {
        if let Some((pixel, _)) = project(view.rect, vp, point) {
            painter.circle_stroke(pixel, 4.0, stroke);
            if is_destination {
                if let Some((from, _)) = project(view.rect, vp, nearby) {
                    let arrow = (pixel - from).normalized() * 18.0;
                    painter.arrow(pixel - arrow, arrow, stroke);
                }
            }
        }
    }
}

pub(in crate::scene_editor) fn binding_warnings(
    ui: &mut egui::Ui,
    component: &str,
    bindings: &[rot_behavior::nav_preview::NavLinkBinding],
) {
    use rot_behavior::nav_preview::NavLinkBindingStatus as Status;
    for binding in bindings.iter().filter(|row| row.component_id == component) {
        let message = match binding.status {
            Status::Bound | Status::Disabled => continue,
            Status::UnboundStart => Text::NavLinkUnboundStart,
            Status::UnboundEnd => Text::NavLinkUnboundEnd,
            Status::UnboundBoth => Text::NavLinkUnboundBoth,
            Status::SameCell => Text::NavLinkSameCell,
            Status::InvalidTransform => Text::NavLinkInvalidTransform,
        };
        ui_kit::status_warning(
            ui,
            &format!(
                "{} ({} {}, {} {}°).",
                message.plain(),
                Text::ComponentRadius.plain(),
                binding.radius,
                Text::ComponentSlopeLimit.plain(),
                binding.max_slope_degrees
            ),
        );
    }
}

/// A Navigation Obstacle: its shape and size, and how far it moves before
/// the ground is updated.
pub(in crate::scene_editor) fn obstacle_fields(ui: &mut egui::Ui, obstacle: &mut NavObstacle) {
    use crate::scene_editor::combo_focus::ComboFocus;
    use crate::scene_editor::component_inspector::vector;
    ui_kit::property_row_with_label(ui, Text::ComponentColliderShape.plain(), |ui, label_id| {
        let salt = "nav-obstacle-shape";
        let focus = ComboFocus::capture(ui, salt);
        let mut chosen = false;
        let name = |shape| match shape {
            ObstacleShape::Box => Text::ComponentBox,
            ObstacleShape::Cylinder => Text::NavObstacleCylinder,
        };
        let response = egui::ComboBox::from_id_salt(salt)
            .selected_text(name(obstacle.shape).plain())
            .width(ui.available_width())
            .truncate()
            .show_ui(ui, |ui| {
                for shape in [ObstacleShape::Box, ObstacleShape::Cylinder] {
                    if ui
                        .selectable_value(&mut obstacle.shape, shape, name(shape).plain())
                        .clicked()
                    {
                        chosen = true;
                        ui.close();
                    }
                }
            })
            .response
            .labelled_by(label_id)
            .on_hover_text(Text::NavObstacleHelp.plain());
        focus.restore(ui, &response, chosen);
        if chosen {
            component_field::note(ui, Text::ComponentColliderShape);
        }
    });
    vector(
        ui,
        Text::NavAreaCenter,
        &mut obstacle.center,
        0.05,
        -NavObstacle::MAX_SIZE..=NavObstacle::MAX_SIZE,
    );
    fn number(
        ui: &mut egui::Ui,
        label: Text,
        value: &mut f32,
        speed: f64,
        range: std::ops::RangeInclusive<f32>,
        hint: Text,
    ) {
        ui_kit::property_row_with_label(ui, label.plain(), |ui, id| {
            component_field::number(ui, value, label, speed, range)
                .labelled_by(id)
                .on_hover_text(hint.plain());
        });
    }
    match obstacle.shape {
        ObstacleShape::Box => {
            vector(
                ui,
                Text::ComponentSize,
                &mut obstacle.size,
                0.05,
                0.01..=NavObstacle::MAX_SIZE,
            );
        }
        ObstacleShape::Cylinder => {
            for (label, value) in [
                (Text::ComponentRadius, &mut obstacle.radius),
                (Text::ComponentHeight, &mut obstacle.height),
            ] {
                number(ui, label, value, 0.05, 0.01..=NavObstacle::MAX_SIZE, label);
            }
        }
    }
    number(
        ui,
        Text::NavObstacleMoveThreshold,
        &mut obstacle.move_threshold,
        0.01,
        0.0..=NavObstacle::MAX_MOVE_THRESHOLD,
        Text::NavObstacleMoveThresholdHelp,
    );
}

pub(in crate::scene_editor) fn area_fields(ui: &mut egui::Ui, area: &mut NavArea) {
    use crate::scene_editor::component_inspector::vector;
    vector(
        ui,
        Text::NavAreaCenter,
        &mut area.center,
        0.05,
        -NavArea::MAX_SIZE..=NavArea::MAX_SIZE,
    );
    vector(
        ui,
        Text::NavAreaSize,
        &mut area.size,
        0.05,
        0.01..=NavArea::MAX_SIZE,
    );
    ui.add_enabled_ui(!area.blocked, |ui| {
        ui_kit::property_row_with_label(ui, Text::NavAreaCost.plain(), |ui, label| {
            component_field::number(
                ui,
                &mut area.cost,
                Text::NavAreaCost,
                0.05,
                NavArea::MIN_COST..=NavArea::MAX_COST,
            )
            .labelled_by(label)
            .on_hover_text(Text::NavAreaCostHelp.plain());
        });
    });
    crate::ui_kit::checkbox_row(ui, &mut area.blocked, Text::NavAreaBlocked.plain())
        .on_hover_text(Text::NavAreaBlockedHelp.plain());
}
