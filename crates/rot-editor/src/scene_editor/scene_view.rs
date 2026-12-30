//! What belongs to one Scene view (P5B-298): its camera, projection, draw
//! mode and switches, its size, and the camera it waits to remember. The
//! selection, the tools, snapping, Undo, Measure and the scene itself are
//! one for the editor and stay in `ComponentWorkspace`.

use rot_render::{CameraState, NavigationOptions};

pub(super) struct SceneView {
    /// The camera, the draw mode, the switches in the view's menus and the
    /// renderer slot the view draws into.
    pub(super) navigation: NavigationOptions,
    /// Width over height as last drawn; `None` while the view is hidden.
    pub(super) aspect: Option<f32>,
    /// When Animate Materials was ticked in this view; `None` is off. Not
    /// saved: each session starts with it off.
    pub(super) animate_materials: Option<std::time::Instant>,
    /// The camera waiting to be remembered and when it last moved.
    pub(super) settle: Option<(CameraState, f64)>,
}

impl SceneView {
    /// A Scene view as the editor opens one. `fit` frames the whole scene on
    /// the first frame.
    pub(super) fn new(fit: bool) -> Self {
        Self {
            navigation: NavigationOptions {
                wording: &crate::strings::VIEWPORT,
                show_editor_grid: true,
                lens_effects: false,
                lod_switching: rot_render::LodSwitching::Steady,
                reset: fit,
                selection_feedback: true,
                ..Default::default()
            },
            aspect: None,
            animate_materials: None,
            settle: None,
        }
    }
}
