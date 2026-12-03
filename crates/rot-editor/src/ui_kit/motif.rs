//! The Rot motif (UX-STANDARDS §9, T-02): thin mycelium line art at low
//! contrast, a three-spore loading indicator and quiet backgrounds for the
//! hub and About. Only the Rot style draws any of it; Plain gets neutral
//! equivalents. Never inside working panels, behind text or in errors.
use crate::strings::Text;
use eframe::egui::{self, epaint::CubicBezierShape, Color32, Pos2, Rect, Stroke};

fn rot(ui: &egui::Ui) -> bool {
    crate::editor_theme::style(ui.ctx()) == crate::editor_theme::Style::Rot
}

/// Line art colour: within about 6% of the surface (§9 "Artwork").
fn faint(ui: &egui::Ui) -> Color32 {
    let palette = crate::editor_theme::colors(ui);
    palette.surface.lerp_to_gamma(palette.text, 0.06)
}

/// A small mushroom on a few mycelium threads, for empty states.
pub fn sprout(ui: &mut egui::Ui) {
    if !rot(ui) {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(egui::vec2(72.0, 44.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let color = faint(ui).lerp_to_gamma(crate::editor_theme::colors(ui).secondary, 0.35);
    let stroke = Stroke::new(1.2, color);
    let c = rect.center();
    let p = |x: f32, y: f32| Pos2::new(c.x + x, c.y + y);
    // Cap and stem.
    painter.add(egui::Shape::line(
        (0..=16)
            .map(|i| {
                let t = std::f32::consts::PI * i as f32 / 16.0;
                p(-11.0 * t.cos(), -4.0 - 9.0 * t.sin())
            })
            .collect(),
        stroke,
    ));
    painter.line_segment([p(-11.0, -4.0), p(11.0, -4.0)], stroke);
    painter.line_segment([p(-2.5, -4.0), p(-3.0, 8.0)], stroke);
    painter.line_segment([p(2.5, -4.0), p(3.0, 8.0)], stroke);
    // The finer threads join the two roots coming out of the stem.
    let left = strand(
        &painter,
        [p(-3.0, 8.0), p(-12.0, 8.5), p(-14.0, 17.0), p(-27.0, 16.0)],
        Stroke::new(1.0, color),
    );
    let right = strand(
        &painter,
        [p(3.0, 8.0), p(13.0, 10.0), p(17.0, 7.0), p(28.0, 12.0)],
        Stroke::new(1.0, color),
    );
    for points in [
        [
            left.sample(0.46),
            p(-18.0, 13.0),
            p(-19.0, 8.0),
            p(-23.0, 9.0),
        ],
        [
            right.sample(0.34),
            p(15.0, 12.0),
            p(15.0, 18.0),
            p(22.0, 19.0),
        ],
    ] {
        strand(&painter, points, Stroke::new(0.65, color));
    }
}

/// Loading: three pulsing spores in Rot, egui's spinner in Plain. Repaints
/// only while shown.
pub fn spinner(ui: &mut egui::Ui, size: f32) -> egui::Response {
    if !rot(ui) {
        return ui.add(egui::Spinner::new().size(size));
    }
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size * 1.5, size), egui::Sense::hover());
    let time = ui.input(|input| input.time);
    let accent = crate::editor_theme::colors(ui).accent;
    let radius = size * 0.12;
    for index in 0..3 {
        let phase = (time * 3.0 - index as f64 * 0.6).sin() as f32 * 0.5 + 0.5;
        let center = Pos2::new(
            rect.left() + rect.width() * (0.2 + 0.3 * index as f32),
            rect.center().y,
        );
        ui.painter().circle_filled(
            center,
            radius * (0.7 + 0.5 * phase),
            accent.gamma_multiply(0.35 + 0.65 * phase),
        );
    }
    ui.ctx().request_repaint();
    response.on_hover_text(Text::Working.plain())
}

/// A low-contrast thread cluster beside the hub title.
pub fn hub_threads(ui: &egui::Ui, rect: Rect) {
    if rot(ui) {
        let palette = crate::editor_theme::colors(ui);
        mycelium(
            ui,
            rect,
            palette.chrome.lerp_to_gamma(palette.accent, 0.17),
            false,
        );
    }
}

/// A small cluster beneath the mark in About.
pub fn about_threads(ui: &mut egui::Ui, width: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 24.0), egui::Sense::hover());
    if rot(ui) {
        let palette = crate::editor_theme::colors(ui);
        mycelium(
            ui,
            rect,
            palette.raised.lerp_to_gamma(palette.text, 0.09),
            true,
        );
    }
}

fn strand(painter: &egui::Painter, points: [Pos2; 4], stroke: Stroke) -> CubicBezierShape {
    let curve = CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, stroke);
    painter.add(curve.clone());
    curve
}

/// Each offshoot starts on its parent curve. Width and contrast fall off as
/// the offshoots divide, leaving open space between branches.
fn mycelium(ui: &egui::Ui, rect: Rect, color: Color32, mirror: bool) {
    let painter = ui.painter_at(rect);
    let p = |x: f32, y: f32| {
        let x = if mirror { 1.0 - x } else { x };
        rect.min + egui::vec2(rect.width() * x, rect.height() * y)
    };
    let root = strand(
        &painter,
        [p(1.02, 0.83), p(0.83, 0.92), p(0.72, 0.39), p(0.53, 0.49)],
        Stroke::new(1.45, color),
    );
    let runner = strand(
        &painter,
        [root.points[3], p(0.40, 0.56), p(0.30, 0.78), p(0.19, 0.61)],
        Stroke::new(1.0, color),
    );
    let upper = strand(
        &painter,
        [
            root.sample(0.38),
            p(0.80, 0.65),
            p(0.76, 0.30),
            p(0.61, 0.24),
        ],
        Stroke::new(1.1, color),
    );
    let lower = strand(
        &painter,
        [
            root.sample(0.73),
            p(0.62, 0.46),
            p(0.62, 0.81),
            p(0.51, 0.89),
        ],
        Stroke::new(0.95, color),
    );
    for points in [
        [upper.points[3], p(0.54, 0.22), p(0.52, 0.32), p(0.46, 0.29)],
        [
            upper.sample(0.74),
            p(0.70, 0.27),
            p(0.70, 0.15),
            p(0.64, 0.11),
        ],
        [
            lower.sample(0.61),
            p(0.62, 0.75),
            p(0.57, 0.69),
            p(0.54, 0.73),
        ],
        [
            runner.sample(0.35),
            p(0.39, 0.61),
            p(0.35, 0.36),
            p(0.25, 0.38),
        ],
        [
            runner.sample(0.68),
            p(0.29, 0.70),
            p(0.26, 0.86),
            p(0.20, 0.85),
        ],
        [
            runner.points[3],
            p(0.14, 0.56),
            p(0.10, 0.49),
            p(0.04, 0.53),
        ],
    ] {
        strand(&painter, points, Stroke::new(0.68, color));
    }
}
