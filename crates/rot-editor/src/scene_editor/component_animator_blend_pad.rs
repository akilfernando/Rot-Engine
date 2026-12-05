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

    // A square view over the clips, with a margin. It does not follow the
    // point, so a drag maps the pointer to the same place throughout; a
    // point outside the view is drawn at its edge.
    let positions: Vec<[f32; 2]> = blend
        .children
        .iter()
        .map(|child| [child.threshold, child.threshold_y])
        .collect();
    let Some(&first) = positions.first() else {
        return;
    };
    let (mut low, mut high) = (first, first);
    for p in &positions {
        for axis in 0..2 {
            low[axis] = low[axis].min(p[axis]);
            high[axis] = high[axis].max(p[axis]);
        }
    }
    let span = (high[0] - low[0]).max(high[1] - low[1]).max(1e-3) * 1.3;
    let centre = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0];
    let square = egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(rect.height()));
    #[cfg(test)]
    ui.data_mut(|data| {
        data.insert_temp(egui::Id::unique("animator-blend-pad-square"), square);
        data.insert_temp(egui::Id::unique("animator-blend-pad-id"), response.id);
    });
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
            moved = Some(from_screen(square.clamp(pos)));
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
        square.clamp(to_screen(point)),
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

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::AnimatorBlendChild;

    struct Pad {
        ctx: egui::Context,
        blend: AnimatorBlendTree,
        shown: Option<[f32; 2]>,
        time: f64,
    }

    impl Pad {
        fn new() -> Self {
            let child = |x: f32, y: f32| AnimatorBlendChild {
                clip: format!("clip-{x}-{y}"),
                threshold: x,
                threshold_y: y,
            };
            Self {
                ctx: egui::Context::default(),
                blend: AnimatorBlendTree {
                    parameter: "move_x".into(),
                    parameter_y: Some("move_y".into()),
                    children: vec![
                        child(0.0, 0.0),
                        child(0.0, 1.0),
                        child(0.0, -1.0),
                        child(-1.0, 0.0),
                        child(1.0, 0.0),
                    ],
                },
                shown: None,
                time: 0.0,
            }
        }

        /// One frame; the point it asks for, which the preview then shows.
        fn frame(&mut self, events: Vec<egui::Event>) -> Option<[f32; 2]> {
            self.time += 0.02;
            let shown = self.shown;
            let blend = &self.blend;
            let mut output = self.ctx.run_ui(
                egui::RawInput {
                    focused: true,
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(400.0, 300.0),
                    )),
                    time: Some(self.time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    begin(ui.ctx(), "animator", shown.map(|point| ("Move", point)));
                    pad(ui, "Move", blend, [0.0, 0.0], str::to_owned);
                },
            );
            output.textures_delta.clear();
            let request = take_request(&self.ctx).map(|(state, point)| {
                assert_eq!(state, "Move");
                point
            });
            if request.is_some() {
                self.shown = request;
            }
            request
        }

        fn square(&self) -> egui::Rect {
            self.ctx
                .data(|data| data.get_temp(egui::Id::unique("animator-blend-pad-square")))
                .unwrap()
        }
    }

    fn pointer(pos: egui::Pos2, pressed: Option<bool>) -> Vec<egui::Event> {
        let mut events = vec![egui::Event::PointerMoved(pos)];
        if let Some(pressed) = pressed {
            events.push(egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
        events
    }

    #[test]
    fn dragging_the_point_follows_the_pointer_without_running_away() {
        let mut pad = Pad::new();
        assert_eq!(pad.frame(Vec::new()), None);
        let square = pad.square();
        // Clips span -1..1 on both axes; the view is 1.3 times that, square.
        let at = |x: f32, y: f32| {
            egui::pos2(
                square.center().x + x / 2.6 * square.width(),
                square.center().y - y / 2.6 * square.height(),
            )
        };
        let close = |point: [f32; 2], want: [f32; 2]| {
            (point[0] - want[0]).abs() < 1e-3 && (point[1] - want[1]).abs() < 1e-3
        };
        pad.frame(pointer(at(0.0, 0.0), Some(true)));
        let mut last = None;
        for step in 1..=10 {
            let target = [0.1 * step as f32, 0.08 * step as f32];
            if let Some(point) = pad.frame(pointer(at(target[0], target[1]), None)) {
                assert!(close(point, target), "{point:?} for {target:?}");
                last = Some(point);
            }
        }
        // Holding still keeps the point where it is: the view does not
        // follow the point, so the same pointer means the same point.
        for _ in 0..5 {
            if let Some(point) = pad.frame(pointer(at(1.0, 0.8), None)) {
                assert!(close(point, [1.0, 0.8]), "{point:?}");
            }
        }
        pad.frame(pointer(at(1.0, 0.8), Some(false)));
        assert!(close(last.unwrap(), [1.0, 0.8]));
        // Past the edge the point stops at the edge of the view.
        pad.frame(pointer(at(0.0, 0.0), Some(true)));
        let edge = (0..4)
            .filter_map(|_| pad.frame(pointer(at(5.0, 0.0), None)))
            .last()
            .unwrap();
        assert!(close(edge, [1.3, 0.0]), "{edge:?}");
    }

    #[test]
    fn the_arrow_keys_move_the_focused_point() {
        let mut pad = Pad::new();
        pad.frame(Vec::new());
        // Focus the pad as Tab would, then step with the keys.
        let id: egui::Id = pad
            .ctx
            .data(|data| data.get_temp(egui::Id::unique("animator-blend-pad-id")))
            .unwrap();
        pad.ctx.memory_mut(|memory| memory.request_focus(id));
        pad.frame(Vec::new());
        assert_eq!(pad.ctx.memory(|memory| memory.focused()), Some(id));
        pad.shown = Some([0.0, 0.0]);
        let key = |key| {
            [true, false]
                .map(|pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .to_vec()
        };
        let step = 2.6 / 40.0;
        let up = pad.frame(key(egui::Key::ArrowUp)).unwrap();
        assert!(
            (up[0]).abs() < 1e-6 && (up[1] - step).abs() < 1e-6,
            "{up:?}"
        );
        let right = pad.frame(key(egui::Key::ArrowRight)).unwrap();
        assert!((right[0] - step).abs() < 1e-6, "{right:?}");
    }
}
