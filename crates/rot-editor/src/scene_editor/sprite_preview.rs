//! The Scene view's sprite preview: with a sprite selected while stopped,
//! Play and Pause step its Default Clip, a chosen clip or its Animation
//! exactly as Play would. It draws the shown frame only and never changes
//! the scene; deselecting or entering Play stops it.
use crate::{strings::Text, ui_kit};
use eframe::egui;
use rot_scene::component_scene::{Component, ComponentScene};
use rot_scene::sorting_layers::SortingLayers;
use rot_scene::sprite::{SpriteDraw, SpriteRenderer};
use rot_scene::sprite_clip::ClipCursor;

/// Ticks are 1/60 s, as Play's are.
const STEP: f64 = 1.0 / 60.0;

#[derive(Default)]
pub(super) struct ScenePreview {
    current: Option<Box<Preview>>,
}

struct Preview {
    component: String,
    authored: SpriteRenderer,
    /// A named clip by index, or the Animation.
    clip: Option<usize>,
    cursor: ClipCursor,
    frame: u32,
    /// The egui time of the last step, and time not yet stepped.
    last: f64,
    accumulator: f64,
}

impl Preview {
    fn new(component: &str, authored: &SpriteRenderer, now: f64) -> Self {
        // The Default Clip, else the first clip, else the Animation.
        let clip = authored
            .default_clip_index()
            .or_else(|| (!authored.clips.is_empty()).then_some(0));
        let mut preview = Self {
            component: component.to_owned(),
            authored: authored.clone(),
            clip,
            cursor: ClipCursor::default(),
            frame: authored.frame,
            last: now,
            accumulator: 0.0,
        };
        preview.choose(clip);
        preview
    }

    /// Show a clip's first frame, paused.
    fn choose(&mut self, clip: Option<usize>) {
        self.clip = clip;
        self.cursor = ClipCursor::default();
        if let Some(playback) = self.authored.playback(clip) {
            self.frame = playback.frame(&self.cursor);
        }
    }

    fn toggle(&mut self, now: f64) {
        if self.cursor.playing {
            self.cursor.playing = false;
        } else if let Some(playback) = self.authored.playback(self.clip) {
            self.cursor.play(&playback, self.frame);
            self.frame = playback.frame(&self.cursor);
        }
        self.last = now;
        self.accumulator = 0.0;
    }

    /// Step whole ticks of the time since the last frame, at most four.
    fn advance(&mut self, now: f64) {
        let elapsed = (now - self.last).clamp(0.0, 4.0 * STEP);
        self.last = now;
        if !self.cursor.playing {
            return;
        }
        let Some(playback) = self.authored.playback(self.clip) else {
            return;
        };
        self.accumulator += elapsed;
        while self.accumulator >= STEP - 1e-9 && self.cursor.playing {
            self.cursor.advance(&playback, STEP);
            self.accumulator -= STEP;
        }
        self.frame = playback.frame(&self.cursor);
    }

    /// The previewed draw, when it differs from the authored frame.
    fn draw(&self, layers: &SortingLayers) -> Option<(String, SpriteDraw)> {
        let sprite = &self.authored;
        if self.frame == sprite.frame {
            return None;
        }
        let draw = SpriteDraw {
            uv_transform: Some(sprite.uv_transform_flipped(
                self.frame,
                sprite.flip_x,
                sprite.flip_y,
            )),
            quad: sprite.quad_change(self.frame, sprite.flip_x, sprite.flip_y),
            sorting_order: sprite.sort_key(layers),
            flips: None,
        };
        Some((SpriteRenderer::material_id(&self.component), draw))
    }
}

impl ScenePreview {
    pub(super) fn clear(&mut self) {
        self.current = None;
    }

    /// The frame the preview shows now, while it is open.
    #[cfg(test)]
    pub(super) fn shown(&self) -> Option<(u32, bool)> {
        self.current
            .as_ref()
            .map(|current| (current.frame, current.cursor.playing))
    }

    /// The first enabled Sprite Renderer on the selected object that has
    /// clips or an Animation gets the overlay; the result is the draw that
    /// replaces its authored frame.
    pub(super) fn draw(
        &mut self,
        ui: &mut egui::Ui,
        surface: &mut rot_render::ViewportSurface,
        scene: &ComponentScene,
        selected: Option<usize>,
        layers: &SortingLayers,
        blocked: bool,
    ) -> Option<(String, SpriteDraw)> {
        use crate::ui_kit::tokens::{CONTROL_HEIGHT, SPACE_S};
        let found = selected
            .and_then(|index| scene.objects.get(index))
            .and_then(|object| {
                object
                    .components
                    .iter()
                    .find_map(|component| match &component.kind {
                        Component::SpriteRenderer(sprite)
                            if component.enabled
                                && (!sprite.clips.is_empty() || sprite.animation.is_some()) =>
                        {
                            Some((component.id.as_str(), sprite))
                        }
                        _ => None,
                    })
            });
        let Some((component, authored)) = found else {
            self.clear();
            return None;
        };
        let now = ui.input(|input| input.time);
        if self
            .current
            .as_ref()
            .is_none_or(|current| current.component != component || current.authored != *authored)
        {
            self.current = Some(Box::new(Preview::new(component, authored, now)));
        }
        let current = self.current.as_mut()?;
        let rect = surface.rect;
        if !rect.is_positive() {
            return None;
        }
        // The bar sits on the Foreground layer: an open dialog, such as the
        // Sprite Editor or Recover Unfinished Work, must still disable it.
        let blocked = blocked || ui.ctx().memory(egui::Memory::top_modal_layer).is_some();
        let shown = egui::Area::new(ui.scope_id().with("sprite-preview-controls"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(rect.center_bottom() - egui::vec2(0.0, CONTROL_HEIGHT + SPACE_S))
            .constrain_to(rect)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.add_enabled_ui(!blocked, |ui| {
                        ui.horizontal(|ui| controls(ui, current, now));
                    });
                });
            });
        surface.input_owned |= ui
            .ctx()
            .pointer_hover_pos()
            .is_some_and(|pointer| shown.response.rect.contains(pointer));
        current.advance(now);
        if current.cursor.playing {
            let wait = (STEP - current.accumulator).max(0.0);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(wait));
        }
        current.draw(layers)
    }
}

/// Preview, the clip choice and Play or Pause.
fn controls(ui: &mut egui::Ui, current: &mut Preview, now: f64) {
    ui.label(Text::SpritePreview.plain());
    let name = |clip: Option<usize>| match clip {
        Some(index) => current.authored.clips[index].name.clone(),
        None => Text::SpritePreviewAnimation.plain().to_owned(),
    };
    let mut chosen = current.clip;
    egui::ComboBox::from_id_salt("sprite-preview-clip")
        .selected_text(name(current.clip))
        .truncate()
        .show_ui(ui, |ui| {
            for index in 0..current.authored.clips.len() {
                ui.selectable_value(&mut chosen, Some(index), name(Some(index)));
            }
            if current.authored.animation.is_some() {
                ui.selectable_value(&mut chosen, None, name(None));
            }
        })
        .response
        .on_hover_text(Text::SpritePreviewHint.plain());
    if chosen != current.clip {
        current.choose(chosen);
    }
    let label = if current.cursor.playing {
        Text::SpritePreviewPause
    } else {
        Text::SpritePreviewPlay
    };
    let response = ui_kit::button(ui, label.plain()).on_hover_text(Text::SpritePreviewHint.plain());
    #[cfg(test)]
    crate::scene_editor::component_field::remember_test_field(
        ui,
        Text::SpritePreviewPlay,
        response.id,
    );
    if response.clicked() {
        current.toggle(now);
    }
}
