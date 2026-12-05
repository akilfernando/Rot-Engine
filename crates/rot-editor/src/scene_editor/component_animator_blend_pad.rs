//! The pad of a two-parameter Blend Tree: each clip's position, and the point
//! the Scene view previews. Dragging the point, or moving it with the arrow
//! keys, previews the blend there without changing the scene.
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::AnimatorBlendTree;

/// The previewed blend of the Animator being drawn: component, state, point.
type Shown = (String, String, [f32; 2]);

fn shown_id() -> egui::Id {
    egui::Id::unique("animator-blend-pad-shown")
}

fn drawing_id() -> egui::Id {
    egui::Id::unique("animator-blend-pad-component")
}

fn request_id() -> egui::Id {
    egui::Id::unique("animator-blend-pad-request")
}

/// Before an Animator's states are drawn: which component they belong to and
/// which of its blends the Scene view previews, at which point.
pub(super) fn begin(ctx: &egui::Context, component_id: &str, shown: Option<(&str, [f32; 2])>) {
    ctx.data_mut(|data| {
        data.insert_temp(drawing_id(), component_id.to_owned());
        data.insert_temp::<Option<Shown>>(
            shown_id(),
            shown.map(|(state, point)| (component_id.to_owned(), state.to_owned(), point)),
        );
        data.remove::<(String, [f32; 2])>(request_id());
    });
}

/// After the states are drawn: the state and point a pad asked to preview.
pub(super) fn take_request(ctx: &egui::Context) -> Option<(String, [f32; 2])> {
    ctx.data_mut(|data| data.remove_temp::<(String, [f32; 2])>(request_id()))
}

/// Draw the pad for one state's two-parameter tree. `defaults` are the
/// parameters' default values, shown when no preview is open.
pub(super) fn pad(
    ui: &mut egui::Ui,
    state: &str,
    blend: &AnimatorBlendTree,
    defaults: [f32; 2],
    clip_name: impl Fn(&str) -> String,
) {
    let previewed = ui.data(|data| {
        let component = data.get_temp::<String>(drawing_id())?;
        let (shown_component, shown_state, point) = data.get_temp::<Option<Shown>>(shown_id())??;
        (shown_component == component && shown_state == state).then_some(point)
    });
    let point = previewed.unwrap_or(defaults);
    let side = ui
        .available_width()
        .min(160.0)
        .max(ui_kit::tokens::MIN_HIT * 4.0);
    let (rect, mut response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), side),
        egui::Sense::click_and_drag() | egui::Sense::FOCUSABLE,
    );
    let label = Text::AnimatorBlendPad.plain();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, ui.is_enabled(), label));
    response = response.on_hover_text(Text::AnimatorBlendPadTip.plain());

    // A square view over the clips and the point, with a margin.
    let positions: Vec<[f32; 2]> = blend
        .children
        .iter()
        .map(|child| [child.threshold, child.threshold_y])
        .collect();
    let (mut low, mut high) = (point, point);
    for p in &positions {
        for axis in 0..2 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    let span = (high[0] - low[0]).max(high[1] - low[1]).max(1e-3) * 1.3;
    let centre = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.height()));
    let to_screen = |p: [f32; 2]| {
        egui::pos2(
            square.center().x + (p[0] - centre[0]) / span * square.width(),
            square.center().y - (p[1] - centre[1]) / span * square.height(),
        )
    };
    let from_screen = |pos: egui::Pos2| {
        [
            centre[0] + (pos.x - square.center().x) / square.width() * span,
            centre[1] - (pos.y - square.center().y) / square.height() * span,
        ]
    };

    let mut moved = None;
    if let Some(pos) = response.interact_pointer_pos() {
        if response.dragged() || response.clicked() {
            moved = Some(from_screen(pos));
        }
    }
    if response.has_focus() {
        // The arrow keys move the point instead of the focus.
        ui.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                response.id,
                egui::EventFilter {
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    ..Default::default()
                },
            );
        });
        let step = span / 40.0;
        let (dx, dy) = ui.input(|input| {
            let key = |key| f32::from(u8::from(input.key_pressed(key)));
            (
                key(egui::Key::ArrowRight) - key(egui::Key::ArrowLeft),
                key(egui::Key::ArrowUp) - key(egui::Key::ArrowDown),
            )
        });
        if dx != 0.0 || dy != 0.0 {
            moved = Some([point[0] + dx * step, point[1] + dy * step]);
        }
    }
    if let Some(next) = moved.filter(|next| *next != point) {
        ui.data_mut(|data| data.insert_temp(request_id(), (state.to_owned(), next)));
    }

    if !ui.is_rect_visible(rect) {
        return;
    }
    let visuals = ui.visuals();
    let painter = ui.painter_at(rect);
    let frame = visuals.widgets.noninteractive.bg_stroke;
    painter.rect(
        square,
        ui_kit::tokens::RADIUS_CONTROL,
        visuals.extreme_bg_color,
        frame,
        egui::StrokeKind::Inside,
    );
    let origin = to_screen([0.0, 0.0]);
    if square.x_range().contains(origin.x) {
        painter.vline(origin.x, square.y_range(), frame);
    }
    if square.y_range().contains(origin.y) {
        painter.hline(square.x_range(), origin.y, frame);
    }
    let hovered = response.hover_pos();
    let mut names = Vec::new();
    for (child, p) in blend.children.iter().zip(&positions) {
        let at = to_screen(*p);
        painter.circle_filled(at, ui_kit::tokens::SPACE_XS, visuals.text_color());
        if hovered.is_some_and(|pos| pos.distance(at) <= ui_kit::tokens::SPACE_S) {
            names.push(clip_name(&child.clip));
        }
    }
    let selection = visuals.selection;
    painter.circle(
        to_screen(point),
        ui_kit::tokens::SPACE_XS + ui_kit::tokens::SPACE_XXS,
        selection.bg_fill,
        selection.stroke,
    );
    if response.has_focus() {
        painter.rect_stroke(
            square,
            ui_kit::tokens::RADIUS_CONTROL,
            egui::Stroke::new(ui_kit::tokens::FOCUS_RING, selection.stroke.color),
            egui::StrokeKind::Inside,
        );
    }
    if !names.is_empty() {
        response.on_hover_text(names.join("\n"));
    }
}
