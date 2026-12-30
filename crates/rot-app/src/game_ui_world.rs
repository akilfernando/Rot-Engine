//! Canvases in the world: painted for the renderer with the same code as a
//! Canvas on screen, in an egui context of their own. That context never
//! shares focus, fonts, the clipboard, repaint requests or the
//! accessibility tree with the window's.
//!
//! The editor's Scene view and Game view, its captures and the player each
//! hold a [`GameUiWorld`] and hand its [`GameUiWorld::painter`] to the
//! renderer. A canvas is painted again only when what it shows changed.
use crate::game_fonts::GameFonts;
use crate::game_ui::GameUiPainter;
use crate::game_ui_text::FitCache;
use crate::{egui, GameUiNavigation, TextureMap};
use egui::{pos2, vec2, Rect};
use rot_render::world_ui::{WorldUi, WorldUiCell, WorldUiMeshes, WorldUiPainter};
use rot_scene::game_ui::world::{UiWorldEntry, UiWorldFrame};
use rot_scene::game_ui::{UiElement, UiFrame, UiOverride};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

/// The canvases one view of the game shows. It costs nothing until a frame
/// has one.
#[derive(Default)]
pub struct GameUiWorld {
    fonts: Arc<GameFonts>,
    canvases: Option<(Arc<Mutex<Canvases>>, WorldUi)>,
}

impl GameUiWorld {
    /// Draw game text with these fonts from the next frame.
    pub fn set_fonts(&mut self, fonts: Arc<GameFonts>) {
        if Arc::ptr_eq(&self.fonts, &fonts) {
            return;
        }
        self.fonts = Arc::clone(&fonts);
        if let Some(mut canvases) = self.lock() {
            canvases.set_fonts(fonts);
        }
    }

    /// What paints this frame's canvases, for the renderer's
    /// `NavigationOptions::world_ui`; none in a frame without one. `ctx` is
    /// the window's, for its largest texture.
    pub fn painter(
        &mut self,
        ctx: &egui::Context,
        frame: Option<&Arc<UiWorldFrame>>,
        textures: &TextureMap,
    ) -> Option<WorldUi> {
        let Some(frame) = frame else {
            // The canvases are gone, and with them all they held.
            self.canvases = None;
            return None;
        };
        let limit = ctx.input(|input| input.max_texture_side);
        let (canvases, painter) = self.canvases.get_or_insert_with(|| {
            let canvases = Canvases::new(Arc::clone(&self.fonts));
            // The window's own fonts, so text is the same as on its Canvas.
            canvases
                .context
                .set_fonts(ctx.fonts(|fonts| fonts.definitions().clone()));
            let canvases = Arc::new(Mutex::new(canvases));
            let painter: Arc<Mutex<dyn WorldUiPainter>> = canvases.clone();
            (canvases, WorldUi::new(painter))
        });
        lock(canvases).begin(frame, textures, limit);
        Some(painter.clone())
    }

    /// Warn again about a Rich Text's mistakes: a new Play session.
    pub fn start_session(&mut self) {
        if let Some(mut canvases) = self.lock() {
            canvases.painter.start_session();
            for canvas in canvases.canvases.values_mut() {
                canvas.shown = None;
                canvas.navigation = None;
            }
        }
    }

    fn lock(&self) -> Option<MutexGuard<'_, Canvases>> {
        self.canvases.as_ref().map(|(canvases, _)| lock(canvases))
    }
}

/// A painter that panicked left at most one canvas half laid out, and the
/// next paint lays it out again.
fn lock(canvases: &Mutex<Canvases>) -> MutexGuard<'_, Canvases> {
    canvases.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What one canvas showed when it was last painted.
struct Shown {
    pixels: [u32; 2],
    plan: Weak<rot_scene::game_ui::UiDrawPlan>,
    /// The whole frame's values by component ID. While this is the same
    /// table, no value changed.
    overrides: Weak<std::collections::BTreeMap<String, UiOverride>>,
    /// Those of this canvas's own components.
    own: Vec<Option<UiOverride>>,
    strings: Arc<std::collections::BTreeMap<String, String>>,
    language: Arc<str>,
    right_to_left: bool,
    prompts: Arc<rot_scene::input::ActionPrompts>,
    /// How its controls look under the pointer.
    look: u64,
    /// Its images, by their address: a reload shows the new one.
    images: Vec<Option<Weak<rot_assets::Texture>>>,
    fonts: u64,
}

#[path = "game_ui_world_input.rs"]
pub(crate) mod input;

/// One canvas, by its object's ID.
#[derive(Default)]
struct Canvas {
    /// Every component whose value a script can change, and every image.
    ids: Vec<String>,
    images: Vec<String>,
    planned: Option<Weak<rot_scene::game_ui::UiDrawPlan>>,
    shown: Option<Shown>,
    revision: u64,
    fit: FitCache,
    /// Present while the pointer is on it or a control still answers.
    navigation: Option<GameUiNavigation>,
}

impl Canvas {
    /// Read its plan again when the scene's plan changed.
    fn plan(&mut self, entry: &UiWorldEntry) {
        let plan = Arc::downgrade(&entry.plan);
        if self.planned.as_ref().is_some_and(|old| old.ptr_eq(&plan)) {
            return;
        }
        self.planned = Some(plan);
        self.ids.clear();
        self.images.clear();
        for row in entry.plan.layers.iter().flat_map(|layer| &layer.rows) {
            self.ids.push(row.rect_id.clone());
            for element in &row.elements {
                self.ids.push(element.id().to_owned());
                if let UiElement::Image { value, .. } = element {
                    self.images.extend(value.texture.clone());
                }
            }
            self.ids
                .extend(row.button.iter().map(|button| button.id.clone()));
            self.ids
                .extend(row.scroll.iter().map(|scroll| scroll.id.clone()));
        }
    }

    fn navigation_look(&self) -> u64 {
        self.navigation.as_ref().map_or(0, GameUiNavigation::look)
    }
}

struct Canvases {
    context: egui::Context,
    /// One painter lays out every canvas, so an image on a hundred of them
    /// is loaded once.
    painter: GameUiPainter,
    fonts: Arc<GameFonts>,
    /// The fonts are set, and wait for a pass to take effect.
    fonts_waiting: bool,
    font_changes: u64,
    /// The images these canvases use, from the host's.
    textures: TextureMap,
    canvases: HashMap<String, Canvas>,
    /// The plan `canvases` was last matched to.
    planned: Option<Weak<rot_scene::game_ui::world::UiWorldPlan>>,
    revisions: u64,
    /// Font and image texels the renderer does not have yet.
    texels: egui::TexturesDelta,
    texture_limit: usize,
    pointer: input::Pointer,
}

impl Canvases {
    fn new(fonts: Arc<GameFonts>) -> Self {
        let mut canvases = Self {
            context: egui::Context::default(),
            painter: GameUiPainter::default(),
            fonts: Arc::default(),
            fonts_waiting: false,
            font_changes: 0,
            textures: TextureMap::default(),
            canvases: HashMap::new(),
            planned: None,
            revisions: 0,
            texels: egui::TexturesDelta::default(),
            texture_limit: 2048,
            pointer: input::Pointer::default(),
        };
        canvases.set_fonts(fonts);
        canvases
    }

    fn set_fonts(&mut self, fonts: Arc<GameFonts>) {
        self.painter.set_fonts(Arc::clone(&fonts));
        self.fonts = fonts;
        self.fonts_waiting = true;
        self.font_changes += 1;
    }

    /// Match the canvases to this frame's plan and find their images.
    fn begin(&mut self, frame: &Arc<UiWorldFrame>, textures: &TextureMap, texture_limit: usize) {
        self.texture_limit = texture_limit;
        let plan = Arc::downgrade(&frame.plan);
        if !self.planned.as_ref().is_some_and(|old| old.ptr_eq(&plan)) {
            self.planned = Some(plan);
            let live: HashSet<&str> = frame
                .plan
                .canvases
                .iter()
                .map(|entry| entry.object.as_str())
                .collect();
            self.canvases.retain(|id, _| live.contains(id.as_str()));
            for entry in &frame.plan.canvases {
                match self.canvases.get_mut(&entry.object) {
                    Some(canvas) => canvas.plan(entry),
                    None => {
                        let mut canvas = Canvas::default();
                        canvas.plan(entry);
                        self.canvases.insert(entry.object.clone(), canvas);
                    }
                }
            }
            self.textures.clear();
        }
        let used = self.canvases.values().flat_map(|canvas| &canvas.images);
        let mut found = 0;
        for id in used {
            let Some(texture) = textures.get(id) else {
                continue;
            };
            found += 1;
            if !(self.textures.get(id)).is_some_and(|old| Arc::ptr_eq(old, texture)) {
                self.textures.insert(id.clone(), Arc::clone(texture));
            }
        }
        // An image that was removed is found on fewer canvases than before.
        if found == 0 {
            self.textures.clear();
        } else {
            self.textures.retain(|id, _| textures.contains_key(id));
        }
    }

    /// One pass of the context, whose new texels are kept for the renderer.
    fn pass(
        &mut self,
        events: Vec<egui::Event>,
        mut run: impl FnMut(&mut Self, &mut egui::Ui),
    ) -> Vec<egui::epaint::ClippedShape> {
        let side = rot_scene::game_ui::world::MAX_CANVAS_PIXELS as f32;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(side, side))),
            max_texture_side: Some(self.texture_limit),
            events,
            ..Default::default()
        };
        let context = self.context.clone();
        let mut output = context.run_ui(input, |ui| run(self, ui));
        self.texels
            .append(std::mem::take(&mut output.textures_delta));
        std::mem::take(&mut output.shapes)
    }

    /// Fonts take effect the pass after they are set.
    fn settle_fonts(&mut self) {
        if std::mem::take(&mut self.fonts_waiting) {
            self.pass(Vec::new(), |canvases, ui| {
                canvases.fonts.family(ui.ctx());
            });
        }
    }
}

impl Drop for Canvases {
    /// Canvases that go before their first picture leave texels nobody needs.
    fn drop(&mut self) {
        self.texels.clear();
    }
}

/// The whole of a canvas's picture, in its own pixels.
fn whole(pixels: [u32; 2]) -> Rect {
    Rect::from_min_size(pos2(0.0, 0.0), vec2(pixels[0] as f32, pixels[1] as f32))
}

/// A canvas's frame with its fitted Texts sized.
fn fitted(
    painter: &mut GameUiPainter,
    cache: &mut FitCache,
    ctx: &egui::Context,
    ui: UiFrame,
    entry: &UiWorldEntry,
    pixels: [u32; 2],
) -> UiFrame {
    painter.with_fit_cache(cache, |painter| {
        painter
            .fit(ctx, &ui, entry.fit.as_ref(), whole(pixels))
            .unwrap_or(ui)
    })
}

impl WorldUiPainter for Canvases {
    fn revision(&mut self, frame: &UiWorldFrame, index: usize, pixels: [u32; 2]) -> u64 {
        let entry = &frame.plan.canvases[index];
        let Some(canvas) = self.canvases.get_mut(&entry.object) else {
            return 0;
        };
        let look = canvas.navigation_look();
        let overrides = Arc::downgrade(&frame.overrides);
        let images = canvas
            .images
            .iter()
            .map(|id| self.textures.get(id).map(Arc::downgrade));
        let own = |id: &String| frame.overrides.get(id);
        let same = canvas.shown.as_mut().is_some_and(|shown| {
            let same = shown.pixels == pixels
                && (shown.plan.as_ptr() == Arc::as_ptr(&entry.plan))
                && shown.look == look
                && shown.fonts == self.font_changes
                && (Arc::ptr_eq(&shown.strings, &frame.strings) || shown.strings == frame.strings)
                && shown.language == frame.language
                && shown.right_to_left == frame.right_to_left
                && (Arc::ptr_eq(&shown.prompts, &frame.prompts) || shown.prompts == frame.prompts)
                && shown
                    .images
                    .iter()
                    .zip(images.clone())
                    .all(|(old, new)| match (old, new) {
                        (Some(old), Some(new)) => old.ptr_eq(&new),
                        (None, None) => true,
                        _ => false,
                    })
                && (shown.overrides.ptr_eq(&overrides)
                    || shown.own.len() == canvas.ids.len()
                        && (shown.own.iter())
                            .zip(&canvas.ids)
                            .all(|(old, id)| old.as_ref() == own(id)));
            if same {
                // Another canvas's value changed: compare by address again.
                shown.overrides.clone_from(&overrides);
            }
            same
        });
        if !same {
            self.revisions += 1;
            canvas.revision = self.revisions;
            canvas.shown = Some(Shown {
                pixels,
                plan: Arc::downgrade(&entry.plan),
                overrides,
                own: canvas.ids.iter().map(|id| own(id).cloned()).collect(),
                strings: Arc::clone(&frame.strings),
                language: Arc::clone(&frame.language),
                right_to_left: frame.right_to_left,
                prompts: Arc::clone(&frame.prompts),
                look,
                images: images.collect(),
                fonts: self.font_changes,
            });
        }
        canvas.revision
    }

    fn paint(&mut self, frame: &UiWorldFrame, cells: &[WorldUiCell]) -> WorldUiMeshes {
        self.settle_fonts();
        let shapes = self.pass(Vec::new(), |canvases, ui| {
            for cell in cells {
                canvases.paint_cell(ui.ctx(), frame, cell);
            }
        });
        WorldUiMeshes {
            primitives: self.context.tessellate(shapes, 1.0),
            textures: std::mem::take(&mut self.texels),
        }
    }
}

impl Canvases {
    /// Lay a canvas out from the origin, where the pointer also finds its
    /// controls, then move it to its cell.
    fn paint_cell(&mut self, ctx: &egui::Context, frame: &UiWorldFrame, cell: &WorldUiCell) {
        let entry = &frame.plan.canvases[cell.canvas];
        let Some(canvas) = self.canvases.get_mut(&entry.object) else {
            return;
        };
        let pixels = [cell.rect.width() as u32, cell.rect.height() as u32];
        let ui = fitted(
            &mut self.painter,
            &mut canvas.fit,
            ctx,
            frame.ui(cell.canvas),
            entry,
            pixels,
        );
        let layer = egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::unique(("rot-world-canvas", cell.canvas)),
        );
        self.painter.paint_world(
            &ctx.layer_painter(layer).with_clip_rect(whole(pixels)),
            whole(pixels),
            &ui,
            &self.textures,
            canvas.navigation.as_ref(),
        );
        ctx.transform_layer_shapes(
            layer,
            egui::emath::TSTransform::from_translation(cell.rect.min.to_vec2()),
        );
    }
}

#[cfg(test)]
#[path = "game_ui_world_tests.rs"]
mod tests;
