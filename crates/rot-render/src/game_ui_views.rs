//! Which picture of a game the pointer is in, for a Canvas in the world:
//! the rectangles and cameras the Game image is drawn with.
use super::*;
use camera_presentation::viewport_rect;
use rot_scene::camera_culling::{hidden_of, hides_without_layers, ObjectLayers};
use rot_scene::camera_output::CameraOutput;
use rot_scene::camera_screen::ScreenView;
use rot_scene::component_scene::TransformCameraPose;

/// One camera's picture on screen.
#[derive(Clone, Debug)]
pub struct GameUiView {
    /// The camera's component ID; none for a view without one.
    pub camera: Option<String>,
    /// Where it is drawn, in points.
    pub rect: egui::Rect,
    pub pose: TransformCameraPose,
    /// The gameplay camera's picture, which the player's own pointer is for.
    pub primary: bool,
    aspect: Option<f32>,
    hidden_layers: u32,
    layers: Option<Arc<ObjectLayers>>,
}

impl GameUiView {
    /// The picture for [`rot_scene::camera_screen::screen_ray`], in points.
    pub fn screen(&self) -> ScreenView {
        let [width, height] = [self.rect.width(), self.rect.height()].map(f64::from);
        ScreenView {
            min: [f64::from(self.rect.min.x), f64::from(self.rect.min.y)],
            size: [width, height],
            aspect: self.aspect.map_or(width / height, f64::from),
        }
    }

    /// Whether its camera hides this object's layer.
    pub fn hides(&self, object: &str) -> bool {
        self.hidden_layers != 0
            && self.layers.as_deref().map_or_else(
                || hides_without_layers(self.hidden_layers),
                |layers| layers.hides(self.hidden_layers, object),
            )
    }
}

/// The pictures a Game image in `rect` is made of, topmost last. `camera` is
/// the gameplay camera's pose as it is drawn, a blend and shake included. A
/// render texture camera's picture is on an object, so it is not one of them.
pub fn game_ui_views(
    frame: &rot_scene::SceneDrawFrame,
    rect: egui::Rect,
    dpi: f32,
    camera: Option<TransformCameraPose>,
) -> Vec<GameUiView> {
    let culling = frame
        .hierarchy()
        .map_or(&[][..], |hierarchy| hierarchy.camera_culling());
    let view = |id: Option<&str>, rect: egui::Rect, pose, primary, aspect| GameUiView {
        camera: id.map(str::to_owned),
        rect,
        pose,
        primary,
        aspect,
        hidden_layers: hidden_of(culling, id),
        layers: frame.object_layers().cloned(),
    };
    let active = frame
        .active_camera()
        .map(|camera| camera.component_id.as_str());
    let content = game_camera_content(frame, rect, dpi, camera);
    let split = frame.has_screen_camera_outputs();
    let mut views = Vec::new();
    if let Some((pose, content)) = camera.zip(content) {
        // A split view draws the gameplay camera at its viewport's shape.
        let aspect = pose.aspect_ratio.filter(|_| !split);
        let order = frame.primary_viewport().map_or(0, |(_, order)| order);
        views.push((order, view(active, content, pose, true, aspect)));
    }
    for output in frame.camera_outputs().iter().filter(|_| split) {
        let CameraOutput::Viewport {
            rect: part, order, ..
        } = output.output.as_ref()
        else {
            continue;
        };
        let id = &*output.component_id;
        let pose = frame.shaken_pose(id, output.pose);
        if let Some(rect) = viewport_rect(rect, dpi, camera, *part, pose.aspect_ratio) {
            views.push((*order, view(Some(id), rect, pose, false, pose.aspect_ratio)));
        }
    }
    views.retain(|(_, view)| view.rect.is_positive());
    // As the regions are drawn.
    views.sort_by(|(a, one), (b, other)| (a, &one.camera).cmp(&(b, &other.camera)));
    views.into_iter().map(|(_, view)| view).collect()
}

#[cfg(test)]
#[path = "game_ui_views_tests.rs"]
mod tests;
