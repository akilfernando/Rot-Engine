//! Follow: the frame's followed points projected through the camera that
//! draws the player's view, and each following element moved there for
//! drawing and input alone. The editor Game view and the player both call
//! [`GameUiPainter::place`] where they used to fit the Canvas.
use crate::egui::{self, Pos2, Rect};
use crate::game_ui::GameUiPainter;
use rot_scene::camera_screen::{world_to_screen, ScreenView};
use rot_scene::component_scene::TransformCameraPose;
use rot_scene::game_ui::follow::UiFollowFrame;
use rot_scene::game_ui::UiFrame;
use rot_scene::SceneDrawFrame;
use std::sync::Arc;

/// The camera the Game UI follows through: a blend in progress, else the
/// gameplay camera with its shake, else the orbit view. The same pose the
/// world is drawn from this frame.
pub fn game_ui_camera(frame: &SceneDrawFrame, ctx: &egui::Context) -> Option<TransformCameraPose> {
    crate::blended_game_camera(frame, ctx)
        .or_else(|| frame.shaken_transform_camera())
        .or_else(|| frame.camera_pose())
}

impl GameUiPainter {
    /// The frame's Canvas as it is drawn on `screen`: fitted Texts sized,
    /// then followed elements placed over their objects as seen by
    /// `camera`. None when neither changes anything.
    pub fn place_with(
        &mut self,
        ctx: &egui::Context,
        frame: &SceneDrawFrame,
        camera: Option<&TransformCameraPose>,
        screen: Rect,
    ) -> Option<UiFrame> {
        let canvas = frame.ui()?;
        let fitted = self.fit(ctx, canvas, frame.ui_fit(), screen);
        let Some(follow) = frame.ui_follow() else {
            return fitted;
        };
        let shown = fitted.as_ref().unwrap_or(canvas);
        // A split view draws the primary camera at the shape of its
        // viewport, which is the rectangle the host gives the Canvas.
        let split = frame.has_screen_camera_outputs();
        Some(follow_on(shown, follow, camera, screen, split))
    }

    /// [`Self::place_with`] through [`game_ui_camera`].
    pub fn place(
        &mut self,
        ctx: &egui::Context,
        frame: &SceneDrawFrame,
        screen: Rect,
    ) -> Option<UiFrame> {
        let camera = game_ui_camera(frame, ctx);
        self.place_with(ctx, frame, camera.as_ref(), screen)
    }
}

/// `ui` with each followed element's anchor point at its point's place on
/// `screen`, or faded out when its object is gone or the point is behind
/// the camera. Size and children are unchanged.
pub fn follow_on(
    ui: &UiFrame,
    follow: &Arc<UiFollowFrame>,
    camera: Option<&TransformCameraPose>,
    screen: Rect,
    split: bool,
) -> UiFrame {
    let view = (screen.width() > 0.0 && screen.height() > 0.0).then(|| {
        let shape = f64::from(screen.width()) / f64::from(screen.height());
        ScreenView {
            min: [f64::from(screen.min.x), f64::from(screen.min.y)],
            size: [f64::from(screen.width()), f64::from(screen.height())],
            aspect: if split {
                shape
            } else {
                camera
                    .and_then(|pose| pose.aspect_ratio)
                    .map_or(shape, f64::from)
            },
        }
    });
    let mut overrides = Arc::clone(&ui.overrides);
    for point in &follow.points {
        let Some(layer) = ui.plan.layers.get(point.layer) else {
            continue;
        };
        let Some(row) = layer.rows.get(point.row) else {
            continue;
        };
        let Some(rect) = ui.row_rect(row) else {
            continue;
        };
        let projected = point
            .point
            .zip(camera.zip(view))
            .and_then(|(world, (pose, view))| world_to_screen(pose, &view, world));
        let place = match projected {
            Some(seen) => match seen.pixel {
                Some([x, y]) => Some(Some(Pos2::new(x as f32, y as f32))),
                // Behind the camera: hidden, or left where it was authored.
                None => (!point.hide_behind_camera).then_some(None),
            },
            None => None,
        };
        let entry = Arc::make_mut(&mut overrides)
            .entry(row.rect_id.clone())
            .or_default();
        match place {
            Some(Some(at)) => {
                // The anchor point on the Canvas, Y up from the bottom.
                let anchor = Pos2::new(
                    screen.left()
                        + screen.width() * (rect.anchor_min[0] + rect.anchor_max[0]) * 0.5,
                    screen.bottom()
                        - screen.height() * (rect.anchor_min[1] + rect.anchor_max[1]) * 0.5,
                );
                let scale = screen.height() / layer.reference_height;
                let position = rect.position();
                let x = position[0] + (at.x - anchor.x) / scale;
                entry.anchored = Some([
                    // A mirrored row puts it as far to the other side.
                    if row.mirrored { -x } else { x },
                    position[1] - (at.y - anchor.y) / scale,
                ]);
                if entry.size.is_none() {
                    entry.size = Some(rect.size());
                }
            }
            Some(None) => {}
            // Opacity 0 takes no pointer input and focus skips it.
            None => entry.opacity = Some(0.0),
        }
    }
    UiFrame {
        overrides,
        // The language, strings and input prompts stay the frame's own.
        ..ui.clone()
    }
}

#[cfg(test)]
#[path = "game_ui_follow_tests.rs"]
mod tests;
