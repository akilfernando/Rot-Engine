//! Vector glyphs for common editor actions. Egui owns interaction and focus.
use crate::strings::Text;
use eframe::egui;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Icon {
    Select,
    Move,
    Rotate,
    Scale,
    Object,
    Folder,
    Mesh,
    Light,
    Camera,
    Remove,
}

impl Icon {
    pub(super) fn button(
        self,
        ui: &mut egui::Ui,
        enabled: bool,
        selected: Option<bool>,
        label: &str,
        shortcut: &str,
    ) -> egui::Response {
        let button = match selected {
            Some(selected) => egui::Button::selectable(selected, "").frame_when_inactive(true),
            None => egui::Button::new("").frame_when_inactive(!matches!(self, Self::Remove)),
        };
        let response = ui.add_enabled(
            enabled,
            button.min_size(egui::Vec2::splat(crate::ui_kit::tokens::CONTROL_HEIGHT)),
        );
        response.widget_info(|| match selected {
            Some(selected) => {
                egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), selected, label)
            }
            None => egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), label),
        });
        if ui.is_rect_visible(response.rect) {
            let color = if !response.enabled() {
                ui.visuals().weak_text_color().gamma_multiply(0.6)
            } else if selected == Some(true) {
                ui.visuals().selection.stroke.color
            } else {
                ui.style().interact(&response).fg_stroke.color
            };
            self.paint(
                ui.painter(),
                response.rect.center(),
                egui::Stroke::new(1.5, color),
            );
        }
        crate::editor_theme::paint_focus_ring(ui, &response);
        let tip = self.tool_tip().map_or(label, |tip| tip.plain());
        let tooltip = if shortcut.is_empty() {
            tip.to_owned()
        } else {
            format!("{tip} ({shortcut})")
        };
        response
            .on_hover_text(&tooltip)
            .on_disabled_hover_text(tooltip)
    }

    /// What a transform tool does, for its toolbar tooltip.
    fn tool_tip(self) -> Option<Text> {
        match self {
            Self::Select => Some(Text::SelectToolTip),
            Self::Move => Some(Text::MoveToolTip),
            Self::Rotate => Some(Text::RotateToolTip),
            Self::Scale => Some(Text::ScaleToolTip),
            _ => None,
        }
    }

    pub(super) fn for_object(object: &rot_scene::component_scene::ObjectNode) -> Self {
        use rot_scene::component_scene::Component;
        object
            .components
            .iter()
            .find_map(|component| match &component.kind {
                Component::Camera { .. } => Some(Self::Camera),
                Component::Light { .. } => Some(Self::Light),
                Component::MeshRenderer { .. } => Some(Self::Mesh),
                _ => None,
            })
            .unwrap_or(Self::Object)
    }

    pub(super) fn paint(self, painter: &egui::Painter, center: egui::Pos2, stroke: egui::Stroke) {
        let point = |x, y| center + egui::vec2(x, y);
        let line = |a, b| painter.line_segment([a, b], stroke);
        let rect = |a, b| {
            painter.rect_stroke(
                egui::Rect::from_min_max(a, b),
                1.0,
                stroke,
                egui::StrokeKind::Middle,
            )
        };
        match self {
            Self::Folder => {
                painter.add(egui::Shape::closed_line(
                    vec![
                        point(-6.5, 5.),
                        point(-6.5, -4.5),
                        point(-2., -4.5),
                        point(-0.5, -2.5),
                        point(6.5, -2.5),
                        point(6.5, 5.),
                    ],
                    stroke,
                ));
            }
            Self::Select => {
                painter.add(egui::Shape::closed_line(
                    vec![
                        point(-5., -8.),
                        point(6., 2.),
                        point(1., 2.),
                        point(3., 7.),
                        point(0., 8.),
                        point(-2., 3.),
                        point(-5., 6.),
                    ],
                    stroke,
                ));
            }
            Self::Move => {
                for offset in [
                    egui::vec2(8., 0.),
                    egui::vec2(-8., 0.),
                    egui::vec2(0., 8.),
                    egui::vec2(0., -8.),
                ] {
                    painter.arrow(center, offset, stroke);
                }
            }
            Self::Rotate => {
                let points: Vec<_> = (0..=16)
                    .map(|i| {
                        let angle = (0.17 + i as f32 * 0.052) * std::f32::consts::TAU;
                        point(angle.cos() * 7.0, angle.sin() * 7.0)
                    })
                    .collect();
                let end = points[16];
                let back = (points[15] - end).normalized();
                let wing = egui::vec2(-back.y, back.x) * 2.6;
                painter.add(egui::Shape::line(points, stroke));
                line(end, end + back * 4.2 + wing);
                line(end, end + back * 4.2 - wing);
            }
            Self::Scale => {
                rect(point(-7., -3.), point(3., 7.));
                painter.arrow(point(-2., 2.), egui::vec2(9., -9.), stroke);
            }
            Self::Object => {
                rect(point(-5., -5.), point(5., 5.));
            }
            Self::Mesh => {
                let top = point(0., -7.);
                let left = point(-6., -4.);
                let right = point(6., -4.);
                let bottom = point(0., 7.);
                painter.add(egui::Shape::closed_line(
                    vec![top, right, point(6., 3.), bottom, point(-6., 3.), left],
                    stroke,
                ));
                let middle = point(0., 0.);
                line(left, middle);
                line(right, middle);
                line(middle, bottom);
            }
            Self::Light => {
                painter.circle_stroke(center, 3.0, stroke);
                for offset in [
                    egui::vec2(0., 1.),
                    egui::vec2(1., 0.),
                    egui::vec2(0., -1.),
                    egui::vec2(-1., 0.),
                ] {
                    line(center + offset * 5., center + offset * 7.);
                }
            }
            Self::Camera => {
                rect(point(-7., -4.), point(2., 4.));
                painter.add(egui::Shape::line(
                    vec![point(2., -1.), point(7., -4.), point(7., 4.), point(2., 1.)],
                    stroke,
                ));
            }
            Self::Remove => {
                line(point(-7., -4.), point(7., -4.));
                line(point(-2., -7.), point(2., -7.));
                painter.add(egui::Shape::line(
                    vec![
                        point(-5., -4.),
                        point(-4., 6.),
                        point(4., 6.),
                        point(5., -4.),
                    ],
                    stroke,
                ));
            }
        }
    }
}
