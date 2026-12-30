//! Up to four Scene views at once (P5B-298).
//!
//! `ComponentWorkspace::view` is the view in use: commands, agents, saved
//! views and Play From Scene View read it without knowing that others exist.
//! The rest wait here. While a view draws it takes that place, so the code
//! that draws and edits is the same for each.
//!
//! Two views matter besides the one drawing. The view *in use* was last
//! pressed, scrolled or chosen by its tab. The *tool* view has the pointer
//! tools: the view under the pointer, or the one a drag began in until the
//! drag ends. The others show the tools' handles and take no press for them.

use super::{component_dock::Pane, scene_view::SceneView, ComponentWorkspace};
use eframe::egui;
use rot_render::{CameraState, NavigationOptions, ViewKey, ViewPreset};
use std::sync::Arc;

pub(super) const COUNT: usize = ViewKey::SCENES.len();

/// Where a view looks when the scene remembers no camera for it: the first
/// is the free one, the others are Top, Front and Right.
pub(super) const START: [Option<ViewPreset>; COUNT] = [
    None,
    Some(ViewPreset::Top),
    Some(ViewPreset::Front),
    Some(ViewPreset::Right),
];

type Particles = Option<Arc<rot_scene::particles::ParticleFrame>>;
type Sprite = Option<(String, rot_scene::sprite::SpriteDraw)>;

#[derive(Default)]
pub(super) struct SceneViews {
    /// The open views but the one in `ComponentWorkspace::view`.
    parked: [Option<SceneView>; COUNT],
    /// The view in `ComponentWorkspace::view`: the one drawing, else the one
    /// in use.
    current: usize,
    pub(super) used: usize,
    tools: usize,
    /// The window the tool view was last drawn in.
    tools_window: Option<egui::ViewportId>,
    /// The view under the pointer, as last drawn.
    pub(super) pointer_in: Option<usize>,
    /// Views to open at their own start, not where the scene left them.
    fresh: [bool; COUNT],
    /// What the previews in the view in use show, for the others to draw.
    pub(super) previews: (Particles, Sprite),
}

impl SceneViews {
    /// The number of the view now in `ComponentWorkspace::view`.
    pub(super) fn current(&self) -> usize {
        self.current
    }

    /// The view now drawing is the one in use.
    pub(super) fn drawing_used(&self) -> bool {
        self.current == self.used
    }

    /// The view now drawing has the pointer tools.
    pub(super) fn drawing_tools(&self) -> bool {
        self.current == self.tools
    }

    /// More than one Scene view is open.
    pub(super) fn several(&self) -> bool {
        self.parked.iter().any(Option::is_some)
    }
}

impl ComponentWorkspace {
    /// The renderer's slot for the Scene view in use.
    pub(super) fn scene_key(&self) -> ViewKey {
        ViewKey::SCENES[self.views.used]
    }

    /// An open Scene view by number.
    pub(super) fn scene_view_slot(&mut self, slot: usize) -> Option<&mut SceneView> {
        if slot == self.views.current {
            Some(&mut self.view)
        } else {
            self.views.parked[slot].as_mut()
        }
    }

    /// The camera of an open Scene view.
    pub(super) fn slot_camera(&self, slot: usize) -> Option<CameraState> {
        if slot == self.views.current {
            self.view.navigation.camera
        } else {
            self.views.parked[slot].as_ref()?.navigation.camera
        }
    }

    /// Every open Scene view's options, with its number.
    pub(super) fn open_navigations(
        &mut self,
    ) -> impl Iterator<Item = (usize, &mut NavigationOptions)> {
        let current = self.views.current;
        std::iter::once((current, &mut self.view.navigation)).chain(
            self.views
                .parked
                .iter_mut()
                .enumerate()
                .filter_map(|(slot, view)| Some((slot, &mut view.as_mut()?.navigation))),
        )
    }

    /// Prefab Mode closed: each view looks at the scene as before. A view
    /// opened since starts at its own camera.
    pub(super) fn restore_navigations(&mut self, before: Vec<(usize, NavigationOptions)>) {
        for (slot, navigation) in self.open_navigations() {
            match before.iter().find(|(parked, _)| *parked == slot) {
                Some((_, parked)) => *navigation = parked.clone(),
                None => {
                    navigation.camera = None;
                    navigation.reset = true;
                    navigation.view_preset = START[slot];
                }
            }
        }
    }

    /// Put view `slot` in `self.view`, opening it if it is new.
    fn enter_view(&mut self, slot: usize) {
        let current = self.views.current;
        if slot == current {
            return;
        }
        let next = match self.views.parked[slot].take() {
            Some(view) => view,
            None => self.open_view(slot),
        };
        self.views.parked[current] = Some(std::mem::replace(&mut self.view, next));
        self.views.current = slot;
    }

    /// Commands act on this view from now on.
    pub(super) fn use_view(&mut self, slot: usize) {
        self.views.used = slot;
        self.enter_view(slot);
    }

    /// A shortcut acts in the Scene view under the pointer.
    pub(super) fn use_view_under_pointer(&mut self) {
        if let Some(slot) = self.views.pointer_in {
            self.use_view(slot);
        }
    }

    /// A new view: where the scene last left it, else looking along its own
    /// axis at what the view in use looks at.
    fn open_view(&mut self, slot: usize) -> SceneView {
        let remembered = self.remembered_camera(slot);
        let fresh = std::mem::take(&mut self.views.fresh[slot]);
        let mut view = SceneView::new(false);
        let navigation = &mut view.navigation;
        navigation.view_key = ViewKey::SCENES[slot];
        navigation.movement_speed = self.view.navigation.movement_speed;
        navigation.metrics = self
            .screen_color_renderer
            .as_ref()
            .and_then(|render| rot_render::view_metrics(render, navigation.view_key));
        match remembered.filter(|_| !fresh && self.prefab_stage.is_none()) {
            Some(camera) => navigation.camera = Some(camera),
            None => {
                navigation.camera = self.view.navigation.camera;
                navigation.reset = navigation.camera.is_none();
                navigation.view_preset = START[slot];
            }
        }
        view
    }

    /// Draw Scene view `slot` into `ui`, then give its place back to the
    /// view in use.
    pub(super) fn draw_scene_view(
        &mut self,
        ui: &mut egui::Ui,
        slot: usize,
        blocked: bool,
    ) -> Option<super::PaintedViewport> {
        self.enter_view(slot);
        self.take_tools(ui, slot);
        // Nobody is using the other views: they keep an image that would
        // come out the same.
        self.view.navigation.keep_still = !self.views.drawing_used();
        let painted = self.viewport(ui, blocked);
        self.enter_view(self.views.used);
        painted
    }

    /// The pointer tools follow the pointer into this view, unless a press
    /// or a drag belongs to another.
    fn take_tools(&mut self, ui: &egui::Ui, slot: usize) {
        let rect = ui.available_rect_before_wrap().intersect(ui.clip_rect());
        let (inside, held, scrolled) = ui.input(|input| {
            (
                input
                    .pointer
                    .hover_pos()
                    .is_some_and(|at| rect.contains(at)),
                input.pointer.any_down() && !input.pointer.any_pressed(),
                input.smooth_scroll_delta != egui::Vec2::ZERO,
            )
        });
        let layer = ui.layer_id();
        let inside = inside
            && ui
                .input(|input| input.pointer.hover_pos())
                .is_some_and(|at| {
                    ui.ctx()
                        .layer_id_at(at)
                        .is_none_or(|over| over.order == layer.order)
                });
        if inside {
            self.views.pointer_in = Some(slot);
            if scrolled && !held {
                self.views.used = slot;
            }
            if slot != self.views.tools && !held && !self.viewport_edit_active() {
                self.views.tools = slot;
                self.views.tools_window = None;
            }
        }
        if slot == self.views.tools {
            // A view that moved to another window lost its drag's pointer.
            let window = ui.ctx().viewport_id();
            if self
                .views
                .tools_window
                .replace(window)
                .is_some_and(|before| before != window)
                && self.viewport_edit_active()
            {
                self.cancel_view_drags();
            }
        }
    }

    /// Before the views draw: forget closed ones, and give the commands and
    /// the tools to views that are shown.
    pub(super) fn settle_scene_views(&mut self) {
        self.views.pointer_in = None;
        if !self.views.several() && !self.extra_view_docked() {
            return;
        }
        let shown = |slot: usize, editor: &Self| editor.pane_drawn(Pane::SCENES[slot]);
        let first = (0..COUNT).find(|slot| shown(*slot, self));
        if !shown(self.views.used, self) {
            // With none shown, the commands go to the first view.
            let slot = first.unwrap_or(0);
            self.use_view(slot);
        }
        if !shown(self.views.tools, self) {
            self.cancel_view_drags();
            self.views.tools = self.views.used;
            self.views.tools_window = None;
        }
        for slot in 1..COUNT {
            if self.views.parked[slot].is_some() && !self.view_docked(slot) {
                self.remember_view_cameras();
                self.views.parked[slot] = None;
            }
        }
        if !self.views.several() {
            self.views.previews = Default::default();
        }
    }

    /// Open `slots` at their own starting cameras when next drawn.
    pub(super) fn start_views_afresh(&mut self) {
        self.use_view(0);
        for slot in 1..COUNT {
            self.views.parked[slot] = None;
            self.views.fresh[slot] = true;
        }
        let navigation = &mut self.view.navigation;
        // Four Views has one perspective view. A 2D view stays flat.
        if !navigation.flat_view && navigation.camera.is_some_and(|camera| camera.orthographic) {
            navigation.view_preset = Some(ViewPreset::Free);
        }
    }

    /// End every drag a Scene view holds, without an edit.
    pub(super) fn cancel_view_drags(&mut self) {
        self.transform_tool.cancel();
        self.collider_tool.cancel();
        self.script_handles.cancel();
        self.area_light_tool.cancel();
        self.tile_tool.cancel_stroke();
        #[cfg(any(target_os = "linux", windows))]
        self.cancel_terrain_stroke();
    }
}
