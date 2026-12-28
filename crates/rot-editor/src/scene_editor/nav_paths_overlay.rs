//! Navigation Paths: each Nav Agent's way ahead, destination and status in
//! Play, and Navigation Areas outlined and tinted by cost.
use super::{projected_segment, Projector};
use crate::ui_kit::palette::Palette;
use eframe::egui;
use glam::DVec3;
use rot_behavior::physics_debug::{NavArea, NavPath};
use rot_scene::debug_draw::{DebugShape, DebugShapeKind};

/// Blocked areas in the error colour, dearer ground in the warning colour,
/// cheaper ground in the success colour, and cost 1 in the text colour.
fn area_color(palette: &Palette, area: &NavArea) -> egui::Color32 {
    if area.blocked {
        palette.error
    } else if area.cost > 1.0 {
        palette.warning
    } else if area.cost < 1.0 {
        palette.success
    } else {
        palette.text
    }
}

fn status_color(palette: &Palette, status: &str) -> egui::Color32 {
    match status {
        "moving" => palette.accent,
        "arrived" => palette.success,
        "unreachable" => palette.error,
        _ => palette.text,
    }
}

/// The box's twelve edges, as corner pairs.
pub(super) const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (2, 3),
    (4, 5),
    (6, 7),
    (0, 2),
    (1, 3),
    (4, 6),
    (5, 7),
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7),
];

/// The tint grows with cost, so dearer ground reads as heavier.
fn tint_strength(area: &NavArea) -> f32 {
    if area.blocked {
        0.35
    } else if area.cost >= 1.0 {
        (0.12 + 0.05 * area.cost.log2()).clamp(0.12, 0.35)
    } else {
        (0.12 - 0.05 * area.cost.log2()).clamp(0.12, 0.35)
    }
}

pub(super) fn areas(
    painter: &egui::Painter,
    projector: Projector,
    palette: &Palette,
    areas: &[NavArea],
) {
    for area in areas {
        let color = area_color(palette, area);
        let corners = area.corners.map(DVec3::from_array);
        // The bottom face, where the area meets the ground.
        let floor: Option<Vec<_>> = [0, 1, 5, 4]
            .iter()
            .map(|&corner| projector.screen(corners[corner]).map(|(pixel, _)| pixel))
            .collect();
        if let Some(floor) = floor {
            painter.add(egui::Shape::convex_polygon(
                floor,
                color.gamma_multiply(tint_strength(area)),
                egui::Stroke::NONE,
            ));
        }
        for (a, b) in EDGES {
            if let Some(points) = projected_segment(projector, corners[a], corners[b]) {
                painter.line_segment(points, egui::Stroke::new(3.0, egui::Color32::BLACK));
                painter.line_segment(points, egui::Stroke::new(1.25, color));
            }
        }
    }
}

pub(super) fn paths(
    painter: &egui::Painter,
    projector: Projector,
    palette: &Palette,
    paths: &[NavPath],
) {
    for path in paths {
        let color = status_color(palette, path.status);
        for pair in path.points.windows(2) {
            let [a, b] = [pair[0], pair[1]].map(DVec3::from_array);
            if let Some(points) = projected_segment(projector, a, b) {
                painter.line_segment(points, egui::Stroke::new(4.0, egui::Color32::BLACK));
                painter.line_segment(points, egui::Stroke::new(2.0, color));
            }
        }
        if let Some((pixel, _)) = path
            .destination
            .and_then(|goal| projector.screen(DVec3::from_array(goal)))
        {
            painter.circle_stroke(pixel, 7.0, egui::Stroke::new(4.0, egui::Color32::BLACK));
            painter.circle_stroke(pixel, 7.0, egui::Stroke::new(2.0, color));
        }
        if let Some((pixel, _)) = path
            .points
            .first()
            .and_then(|here| projector.screen(DVec3::from_array(*here) + DVec3::Y * 1.2))
        {
            let font = egui::FontId::proportional(12.0);
            let text = path.status;
            painter.text(
                pixel + egui::vec2(1.0, 1.0),
                egui::Align2::CENTER_BOTTOM,
                text,
                font.clone(),
                egui::Color32::BLACK,
            );
            painter.text(pixel, egui::Align2::CENTER_BOTTOM, text, font, color);
        }
    }
}

/// The same paths as debug lines, for the Game view.
pub(super) fn shapes(palette: &Palette, paths: &[NavPath], out: &mut Vec<DebugShape>) {
    let point = |p: [f64; 3]| p.map(|value| value as f32);
    for path in paths {
        let color = status_color(palette, path.status).to_normalized_gamma_f32();
        let shape = |kind| DebugShape {
            kind,
            color,
            depth_test: false,
        };
        for pair in path.points.windows(2) {
            out.push(shape(DebugShapeKind::Line {
                from: point(pair[0]),
                to: point(pair[1]),
            }));
        }
        if let Some(goal) = path.destination {
            out.push(shape(DebugShapeKind::Sphere {
                center: point(goal),
                radius: 0.2,
            }));
        }
        if let Some(here) = path.points.first() {
            out.push(shape(DebugShapeKind::Text {
                position: point([here[0], here[1] + 1.2, here[2]]),
                text: path.status.into(),
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn game_view_shapes_follow_each_path() {
        let palette = &crate::ui_kit::palette::DARK;
        let paths = [
            NavPath {
                object: "walker".into(),
                points: vec![[0.0; 3], [1.0, 0.0, 0.0], [1.0, 0.0, 2.0]],
                destination: Some([1.0, 0.0, 2.0]),
                status: "moving",
            },
            NavPath {
                object: "idle".into(),
                points: vec![[5.0, 0.0, 5.0]],
                destination: None,
                status: "idle",
            },
        ];
        let mut drawn = Vec::new();
        shapes(palette, &paths, &mut drawn);
        let kinds: Vec<_> = drawn
            .iter()
            .map(|shape| match &shape.kind {
                DebugShapeKind::Line { .. } => "line",
                DebugShapeKind::Sphere { .. } => "goal",
                DebugShapeKind::Text { text, .. } => {
                    if text.as_ref() == "moving" {
                        "moving"
                    } else {
                        "idle"
                    }
                }
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["line", "line", "goal", "moving", "idle"]);
        assert!(drawn.iter().all(|shape| !shape.depth_test));
        assert_eq!(
            drawn[0].color,
            palette.accent.to_normalized_gamma_f32(),
            "moving paths in the accent colour"
        );
    }

    #[test]
    fn areas_are_coloured_by_what_they_do() {
        let palette = &crate::ui_kit::palette::DARK;
        let area = |cost, blocked| NavArea {
            object: String::new(),
            corners: [[0.0; 3]; 8],
            cost,
            blocked,
        };
        assert_eq!(area_color(palette, &area(5.0, true)), palette.error);
        assert_eq!(area_color(palette, &area(5.0, false)), palette.warning);
        assert_eq!(area_color(palette, &area(0.5, false)), palette.success);
        assert_eq!(area_color(palette, &area(1.0, false)), palette.text);
        assert!(tint_strength(&area(100.0, false)) > tint_strength(&area(2.0, false)));
    }
}
