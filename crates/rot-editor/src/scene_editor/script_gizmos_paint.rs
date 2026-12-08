//! Script Gizmos: the shapes editor scripts drew, painted over the Scene
//! view beside the physics overlay. Lines carry a dark under-stroke so they
//! read on any ground; labels sit at their projected point. Everything is
//! clipped to the view and drawn on top: depth-tested lines are not
//! supported here.
use super::{outlines::projected_segment, Projector};
use eframe::egui;
use glam::DVec3;
use rot_scene::debug_draw::{DebugShape, DebugShapeKind};

fn color(rgba: [f32; 4]) -> egui::Color32 {
    let [r, g, b, a] = rgba.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
    egui::Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub(in crate::scene_editor) fn paint(
    ui: &egui::Ui,
    viewport: &rot_render::ViewportInteraction,
    shapes: &[DebugShape],
) {
    if shapes.is_empty() {
        return;
    }
    let mut projector = Projector::new(viewport);
    projector.rect = viewport.player_content.unwrap_or(viewport.rect);
    let painter = ui.painter().with_clip_rect(projector.rect);
    let under = egui::Stroke::new(3.5, egui::Color32::from_black_alpha(200));
    for shape in shapes {
        let stroke = egui::Stroke::new(1.5, color(shape.color));
        if let DebugShapeKind::Text { position, text } = &shape.kind {
            let Some((pixel, _)) = projector.screen(DVec3::from_array(position.map(f64::from)))
            else {
                continue;
            };
            let font = egui::FontId::proportional(12.0);
            painter.text(
                pixel + egui::vec2(1.0, 1.0),
                egui::Align2::CENTER_BOTTOM,
                text,
                font.clone(),
                egui::Color32::BLACK,
            );
            painter.text(pixel, egui::Align2::CENTER_BOTTOM, text, font, stroke.color);
            continue;
        }
        shape.segments(|segment| {
            let [from, to] =
                [segment.from, segment.to].map(|p| DVec3::from_array(p.map(f64::from)));
            if let Some(points) = projected_segment(projector, from, to) {
                painter.line_segment(points, under);
                painter.line_segment(points, stroke);
            }
        });
    }
}
