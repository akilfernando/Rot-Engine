//! While a component number is dragged in the Inspector, the Scene view and
//! the Camera Preview draw a copy of the scene that holds the unfinished
//! value. The copy is never saved, put in Undo or given to an AI app, and
//! release writes the value to the scene as one step.
use super::{component_field, component_markers, ComponentWorkspace};
use eframe::egui;
use rot_render::component_preview::ComponentPreview;
use rot_scene::component_scene::{ComponentScene, ComponentSession, ObjectNode};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

/// How long the editor may take to draw one movement. After two slower ones
/// in a row, the rest of the drag is drawn on release.
pub(super) const MOVEMENT_BUDGET: Duration = Duration::from_millis(16);

/// What the Scene view leaves out of its projection, as of the last refresh.
#[derive(Default)]
pub(super) struct ViewFilter {
    pub hidden: BTreeSet<String>,
    pub lights_only: BTreeSet<String>,
    pub locked: BTreeSet<String>,
}

/// One drag of a component number, from its first change to its end.
pub(super) struct ValuePreview {
    revision: u64,
    /// The edited objects by row, as of the last movement.
    last: Vec<(usize, ObjectNode)>,
    /// The copy, made at the first movement. It is what `shown` was made
    /// from, and holds any older value while nothing is shown.
    scene: Option<Box<ComponentScene>>,
    shown: Option<Shown>,
    /// Movements in a row that took longer than the budget.
    slow: u8,
    /// The Inspector was drawn since the last frame began.
    inspected: bool,
}

struct Shown {
    projection: ComponentPreview,
    markers: component_markers::Guides,
    stamp: u64,
}

impl ValuePreview {
    fn shown(&self) -> Option<(&Shown, &ComponentScene)> {
        Some((self.shown.as_ref()?, self.scene.as_deref()?))
    }

    /// `shown_scene`, for a caller that changes other parts of the editor.
    pub(super) fn scene_or<'a>(
        preview: &'a Option<Self>,
        session: &'a ComponentSession,
    ) -> &'a ComponentScene {
        (preview.as_ref().and_then(Self::shown)).map_or_else(|| session.scene(), |(_, scene)| scene)
    }

    pub(super) fn projection(&self) -> Option<&ComponentPreview> {
        self.shown().map(|(shown, _)| &shown.projection)
    }

    /// Draw `objects` in place of the scene's own. A value the scene would
    /// refuse is not drawn: the last good picture stays.
    fn draw(
        &mut self,
        editor: &mut ComponentWorkspace,
        mut objects: Vec<(usize, ObjectNode)>,
        started: Instant,
    ) {
        if self.slow >= 2 || editor.current_animation_preview().is_some() {
            return;
        }
        let mut scene = (self.scene.take())
            .unwrap_or_else(|| Box::new(ComponentScene::clone(editor.session.scene())));
        let mut swap = |scene: &mut ComponentScene| {
            for (row, object) in &mut objects {
                std::mem::swap(&mut scene.objects[*row], object);
            }
        };
        swap(&mut scene);
        match editor.project_edited(&scene) {
            Ok((projection, _)) => {
                editor.value_stamps += 1;
                self.shown = Some(Shown {
                    projection,
                    markers: component_markers::guides(&scene, &editor.rows, &editor.parents),
                    stamp: editor.value_stamps,
                });
            }
            Err(_) => swap(&mut scene),
        }
        self.scene = Some(scene);
        if started.elapsed() <= editor.value_budget {
            self.slow = 0;
            return;
        }
        self.slow += 1;
        if self.slow >= 2 {
            self.shown = None;
            self.scene = None;
        }
    }
}

impl ComponentWorkspace {
    /// The scene the Scene view and the Camera Preview draw: the document,
    /// or the copy with the number being dragged.
    pub(super) fn shown_scene(&self) -> &ComponentScene {
        ValuePreview::scene_or(&self.value_preview, &self.session)
    }

    /// Changes whenever `shown_scene` does, for what is kept by revision.
    pub(super) fn shown_stamp(&self) -> u64 {
        self.shown_value().map_or_else(
            || self.session.revision(),
            |(shown, _)| u64::MAX - shown.stamp,
        )
    }

    /// The projection of `shown_scene`.
    pub(super) fn shown_projection(&self) -> Option<&ComponentPreview> {
        (self.value_preview.as_ref())
            .and_then(ValuePreview::projection)
            .or(self.preview.as_ref().ok())
    }

    pub(super) fn shown_markers(&self) -> &component_markers::Guides {
        self.shown_value()
            .map_or(&self.component_markers, |(shown, _)| &shown.markers)
    }

    fn shown_value(&self) -> Option<(&Shown, &ComponentScene)> {
        self.value_preview.as_ref()?.shown()
    }

    /// Let dragged numbers write their unfinished value into the Inspector's
    /// draft, which the caller puts back. Returns whether one may. Not in the
    /// frame a drag starts: a press also ends typing in another field, whose
    /// text goes into the draft in that frame and has to be saved.
    pub(super) fn begin_value_drag(&self, ui: &egui::Ui, blocked: bool) -> bool {
        let ctx = ui.ctx();
        if blocked || self.runtime.in_play_mode() || ctx.dragged_id().is_none() {
            return false;
        }
        if ctx.drag_started_id().is_some() {
            // The first movement shows even when the pointer then rests.
            ctx.request_repaint();
            return false;
        }
        component_field::begin_live(ui);
        true
    }

    /// Show `objects`, which hold the value of a drag that goes on.
    /// `started` is when this movement's work began.
    pub(super) fn stage_value_preview(
        &mut self,
        ctx: &egui::Context,
        objects: Vec<(usize, ObjectNode)>,
        started: Instant,
    ) {
        let saved = &self.session.scene().objects;
        let at_rest = (objects.iter()).all(|(row, object)| saved.get(*row) == Some(object));
        let mut preview = match self.value_preview.take() {
            Some(preview) => preview,
            None if at_rest => return,
            None => ValuePreview {
                revision: self.session.revision(),
                last: Vec::new(),
                scene: None,
                shown: None,
                slow: 0,
                inspected: true,
            },
        };
        if preview.last != objects {
            preview.last.clone_from(&objects);
            if at_rest {
                preview.shown = None;
            } else {
                preview.draw(self, objects, started);
            }
            self.value_picture_changed();
            ctx.request_repaint();
        }
        self.value_preview = Some(preview);
    }

    /// The drag ended, or nothing is dragged: show the document again.
    pub(super) fn finish_value_preview(&mut self, ctx: &egui::Context) {
        if self.value_preview.take().is_some() {
            self.value_picture_changed();
            ctx.request_repaint();
        }
    }

    /// Put a dragged number back. The Inspector ends the drag itself when it
    /// is drawn next, so the rest of the movement does nothing.
    pub(super) fn interrupt_value_preview(&mut self) {
        if self.value_preview.take().is_none() {
            return;
        }
        self.value_picture_changed();
        self.value_drag_ended = true;
        // Several objects keep the dragged text in their shared draft.
        if self.multi_draft.is_some() {
            self.rebuild_draft();
        }
    }

    /// Before the Inspector draws its fields: end a drag that was
    /// interrupted, or whose scene changed under it.
    pub(super) fn settle_value_preview(&mut self, ui: &mut egui::Ui, stop: bool) {
        let revision = self.session.revision();
        if let Some(preview) = &mut self.value_preview {
            preview.inspected = true;
            if stop || preview.revision != revision {
                self.interrupt_value_preview();
            }
        }
        if std::mem::take(&mut self.value_drag_ended) {
            component_field::end_drag(ui.ctx());
            ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            ui.ctx().request_repaint();
        }
    }

    /// At the start of a frame: an Inspector that is no longer drawn can end
    /// no drag.
    pub(super) fn check_value_preview(&mut self, interrupted: bool) {
        let drawn = (self.value_preview.as_mut())
            .is_none_or(|preview| std::mem::take(&mut preview.inspected));
        if interrupted || !drawn {
            self.interrupt_value_preview();
        }
    }

    /// A capture of the earlier picture no longer matches the view.
    fn value_picture_changed(&mut self) {
        #[cfg(any(unix, windows))]
        {
            self.capture.epoch += 1;
        }
    }
}
