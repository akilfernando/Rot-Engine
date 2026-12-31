//! Layout and paint of Canvas objects, below the legacy HUD.
use crate::{bidi_text, GameUiNavigation, TextureMap};
use eframe::egui;
use egui::text::LayoutJob;
use egui::{pos2, vec2, Align, Color32, FontId, Painter, Pos2, Rect, TextureHandle};
use rot_scene::game_ui::{
    UiAlignY, UiElement, UiFillDirection, UiFrame, UiImage, UiImageDrawAs, UiInputContentType,
    UiRect, UiRow, UiText,
};
use rot_scene::localization::direction::TextDirection;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

#[path = "game_ui_password.rs"]
pub(crate) mod password;

/// A stopped Game pane's Rect Transform geometry, in Canvas and row paint order.
/// The rows use scene indices from the same draw frame.
#[derive(Default)]
pub struct CanvasGeometry {
    pub rows: Vec<CanvasRowGeometry>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasRowGeometry {
    pub owner_index: usize,
    /// Scene index of the Layout Group placing this row, if any.
    pub layout_parent: Option<usize>,
    /// Resolved Rect Transform before clipping, in egui points.
    pub rect: Rect,
    /// The final painter clip, including the Game content and scroll viewports.
    pub clip: Rect,
    /// Egui points per Canvas reference unit.
    pub scale: f32,
    /// The row has an enabled visual or interactive component.
    pub pickable: bool,
}

impl CanvasGeometry {
    pub fn row(&self, owner_index: usize) -> Option<&CanvasRowGeometry> {
        self.rows.iter().find(|row| row.owner_index == owner_index)
    }

    pub fn pick(&self, pos: Pos2) -> Option<&CanvasRowGeometry> {
        self.pick_including(pos, None)
    }

    /// A Rect selected from the Hierarchy participates at its own depth,
    /// even when it has no visual or interactive components.
    pub fn pick_including(
        &self,
        pos: Pos2,
        selected_owner: Option<usize>,
    ) -> Option<&CanvasRowGeometry> {
        self.rows.iter().rev().find(|row| {
            (row.pickable || selected_owner == Some(row.owner_index))
                && row.rect.is_positive()
                && row.clip.is_positive()
                && row.rect.contains(pos)
                && row.clip.contains(pos)
        })
    }
}

struct DesignPaint<'a> {
    draft: Option<(usize, &'a UiRect)>,
    geometry: &'a mut CanvasGeometry,
}

#[derive(Default)]
pub struct GameUiPainter {
    rects: Vec<Rect>,
    tints: Vec<[f32; 4]>,
    /// Per row: its opacity times those of the rows above it.
    opacities: Vec<f32>,
    /// Texts and Input Fields whose Font is not in the Game Fonts list,
    /// with that path: each is warned about once.
    missing_fonts: std::cell::RefCell<HashSet<(String, String)>>,
    /// Per row: the rectangle its children are cut to (a scrolling group's
    /// viewport or a Clip Children rect, within what clips the row), and
    /// the one that cuts the row itself.
    views: Vec<Option<Rect>>,
    clips: Vec<Option<Rect>>,
    plan: Option<Weak<rot_scene::game_ui::UiDrawPlan>>,
    textures: HashMap<String, (Weak<rot_assets::Texture>, TextureHandle)>,
    /// The project's fonts for game text; none uses the built-in font.
    fonts: Arc<crate::game_fonts::GameFonts>,
    /// Rich Texts whose tags are a mistake, by component ID: each is
    /// warned about once a session.
    rich_mistakes: std::cell::RefCell<HashSet<String>>,
    /// Fitted Texts' measured sizes and the plan last placed by them.
    fit_cache: crate::game_ui_text::FitCache,
}

impl GameUiPainter {
    /// Draw game text with these fonts from the next frame.
    pub fn set_fonts(&mut self, fonts: Arc<crate::game_fonts::GameFonts>) {
        self.fonts = fonts;
    }

    /// Warn again about a Rich Text's mistakes: a new Play session.
    pub fn start_session(&mut self) {
        self.rich_mistakes.get_mut().clear();
    }

    /// Rich Texts warned about for tags that are a mistake, by component ID.
    pub fn rich_mistakes(&self) -> Vec<String> {
        let mut ids: Vec<_> = self.rich_mistakes.borrow().iter().cloned().collect();
        ids.sort();
        ids
    }

    /// How many times a fitted Text has been laid out to be measured.
    pub fn measured(&self) -> u64 {
        self.fit_cache.measured
    }

    /// The frame with each fitted Text's rectangle sized to its text, as
    /// drawn on `screen`, or none when no Text fits (`fit` is the draw
    /// frame's [`rot_scene::SceneDrawFrame::ui_fit`]). Use the result for
    /// painting and for input alike. A Text is measured again only when its
    /// text, tags, faces, size, wrap width or the Canvas scale changed, so
    /// an unchanged frame measures nothing and keeps the same plan.
    pub fn fit(
        &mut self,
        ctx: &egui::Context,
        ui: &UiFrame,
        fit: Option<&Arc<rot_scene::game_ui::fit::UiFitPlan>>,
        screen: Rect,
    ) -> Option<UiFrame> {
        let fit = fit?;
        let default = self.fonts.family(ctx);
        let mut cache = std::mem::take(&mut self.fit_cache);
        cache.begin(&ui.plan);
        let fitted = ui.fit(fit, [screen.width(), screen.height()], &mut |request| {
            let faces = self.faces(ctx, request.id, request.style, request.rich, &default);
            cache.size(ctx, &request, &faces, ui.text_direction(), || {
                let runs = request
                    .rich
                    .then(|| self.runs(request.id, request.text))
                    .flatten();
                let width = request
                    .wrap
                    .map_or(f32::INFINITY, |wrap| wrap * request.scale);
                crate::game_ui_text::layout_job(
                    ui.direction.right_to_left,
                    request.style,
                    request.text,
                    runs.as_deref(),
                    &faces,
                    request.scale,
                    width,
                    [1.0; 4],
                    [1.0; 4],
                )
            })
        });
        let plan = cache.plan(&ui.plan, &fitted);
        self.fit_cache = cache;
        Some(ui.with_fitted(&fitted, plan))
    }

    /// [`Self::fit`] with one canvas's own measurements: this painter draws
    /// every canvas in the world.
    pub(crate) fn with_fit_cache<R>(
        &mut self,
        cache: &mut crate::game_ui_text::FitCache,
        run: impl FnOnce(&mut Self) -> R,
    ) -> R {
        std::mem::swap(&mut self.fit_cache, cache);
        let result = run(self);
        std::mem::swap(&mut self.fit_cache, cache);
        result
    }

    /// Paint one of many canvases that share their images: `textures` holds
    /// those of all of them, and an image goes when it is not in it.
    pub(crate) fn paint_world(
        &mut self,
        painter: &Painter,
        screen: Rect,
        ui: &UiFrame,
        textures: &TextureMap,
        navigation: Option<&GameUiNavigation>,
    ) {
        self.plan = Some(Arc::downgrade(&ui.plan));
        self.paint_with_navigation(painter, screen, ui, textures, navigation);
    }

    /// The faces a Text draws with: its Font, and for a Rich Text its Bold
    /// and Italic Fonts when they are in the Game Fonts list.
    fn faces(
        &self,
        ctx: &egui::Context,
        id: &str,
        style: &UiText,
        rich: bool,
        default: &egui::FontFamily,
    ) -> crate::game_ui_text::Faces {
        let regular = self.font_family(ctx, id, &style.font, default);
        let face = |path: &str| {
            (rich && !path.is_empty())
                .then(|| self.font_family(ctx, id, path, &regular))
                .filter(|_| self.fonts.family_for(ctx, path).is_some())
        };
        crate::game_ui_text::Faces {
            bold: face(&style.bold_font),
            italic: face(&style.italic_font),
            regular,
        }
    }

    /// A Rich Text's runs, or none when its tags are a mistake: it then
    /// shows as typed, with one warning naming it.
    fn runs(&self, id: &str, text: &str) -> Option<Vec<rot_scene::game_ui::rich::UiRun>> {
        match rot_scene::game_ui::rich::parse(text) {
            Ok(runs) => Some(runs),
            Err(mistake) => {
                if self.rich_mistakes.borrow_mut().insert(id.to_owned()) {
                    log::warn!(
                        target: "rot_game_ui",
                        "Text {id} shows its tags as typed: {mistake}"
                    );
                }
                None
            }
        }
    }

    pub fn clear(&mut self) {
        if self.plan.take().is_some() {
            self.textures.clear();
        }
    }

    pub fn paint(&mut self, painter: &Painter, screen: Rect, ui: &UiFrame, textures: &TextureMap) {
        self.paint_with_navigation(painter, screen, ui, textures, None);
    }

    pub fn paint_with_navigation(
        &mut self,
        painter: &Painter,
        screen: Rect,
        ui: &UiFrame,
        textures: &TextureMap,
        navigation: Option<&GameUiNavigation>,
    ) {
        self.paint_impl::<false>(painter, screen, ui, textures, navigation, None);
    }

    /// Paint authored Canvas controls and capture their layout without gameplay
    /// navigation. A draft replaces one freely positioned Rect Transform and
    /// its children resolve against the new bounds in the same layout pass.
    pub fn paint_design(
        &mut self,
        painter: &Painter,
        screen: Rect,
        ui: &UiFrame,
        textures: &TextureMap,
        draft: Option<(usize, &UiRect)>,
        geometry: &mut CanvasGeometry,
    ) {
        geometry.rows.clear();
        self.paint_impl::<true>(
            painter,
            screen,
            ui,
            textures,
            None,
            Some(DesignPaint { draft, geometry }),
        );
    }

    fn paint_impl<const DESIGN: bool>(
        &mut self,
        painter: &Painter,
        screen: Rect,
        ui: &UiFrame,
        textures: &TextureMap,
        navigation: Option<&GameUiNavigation>,
        mut design: Option<DesignPaint<'_>>,
    ) {
        self.retain_textures(ui, textures);
        let family = self.fonts.family(painter.ctx());
        let painter = painter.with_clip_rect(screen.intersect(painter.clip_rect()));
        let tint_buttons = ui.plan.has_buttons;
        for layer in &ui.plan.layers {
            let scale = screen.height() / layer.reference_height;
            if scale <= 0.0 {
                continue;
            }
            self.rects.clear();
            self.tints.clear();
            self.opacities.clear();
            self.views.clear();
            self.clips.clear();
            let position = |scroll: &rot_scene::game_ui::UiScroll, rect: Rect| match navigation {
                Some(navigation) => navigation.scroll_position(&scroll.id),
                None if !DESIGN => ui.scroll_value(scroll).map_or(0.0, |fraction| {
                    let (_, _, limit) = scroll_view(scroll, rect, scale, 0.0);
                    fraction * limit
                }),
                None => 0.0,
            };
            let clip_parents = ui.clip_parents(layer);
            for (index, row) in layer.rows.iter().enumerate() {
                let parent = row.parent.map_or(screen, |index| self.rects[index]);
                let draft = if DESIGN && !row.layout_controlled {
                    design.as_ref().and_then(|design| {
                        design
                            .draft
                            .filter(|(owner, _)| *owner == row.owner_index)
                            .map(|(_, rect)| rect)
                    })
                } else {
                    None
                };
                // A script's position and size replace the authored ones.
                let current = ui.row_rect(row);
                let mut rect = draft
                    .or(current.as_deref())
                    .map_or(parent, |rect| resolve_rect(parent, rect, scale));
                if !DESIGN {
                    rect = placed_rect(
                        ui,
                        &row.elements,
                        screen,
                        rect,
                        painter.ctx().pixels_per_point(),
                    );
                }
                // A scrolling parent shifts this row; the nearest scrolling
                // or Clip Children row above clips it.
                if let Some(scroll) = row
                    .parent
                    .and_then(|index| layer.rows[index].scroll.as_ref())
                {
                    rect = rect
                        .translate(scroll_view(scroll, parent, scale, position(scroll, parent)).1);
                }
                let clip = UiFrame::clip_parent(layer, clip_parents.as_deref(), index)
                    .and_then(|index| self.views[index]);
                self.views.push(
                    cut_for_children(ui, row, rect, scale)
                        .map(|cut| clip.map_or(cut, |clip| cut.intersect(clip))),
                );
                self.clips.push(clip);
                self.rects.push(rect);
                let opacity =
                    row.parent.map_or(1.0, |index| self.opacities[index]) * ui.row_opacity(row);
                self.opacities.push(opacity);
                let clipped;
                let painter = match clip {
                    Some(clip) => {
                        clipped = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                        &clipped
                    }
                    None => &painter,
                };
                if DESIGN {
                    let layout_parent = row
                        .parent
                        .filter(|_| row.layout_controlled)
                        .map(|index| layer.rows[index].owner_index);
                    design
                        .as_mut()
                        .expect("design paint captures geometry")
                        .geometry
                        .rows
                        .push(CanvasRowGeometry {
                            owner_index: row.owner_index,
                            layout_parent,
                            rect,
                            clip: painter.clip_rect(),
                            scale,
                            pickable: !row.elements.is_empty() || row.button.is_some(),
                        });
                }
                let tint = if tint_buttons {
                    let mut inherited = row.parent.map_or([1.0; 4], |index| self.tints[index]);
                    if let Some(button) = &row.button {
                        let color = navigation.map_or_else(
                            || {
                                if ui.interactable(button) {
                                    button.style.normal
                                } else {
                                    button.style.disabled
                                }
                            },
                            |navigation| navigation.tint(ui, button),
                        );
                        inherited = multiply_color(inherited, color);
                    }
                    self.tints.push(inherited);
                    inherited
                } else {
                    [1.0; 4]
                };
                // Opacity fades the row's colors; at 1 they are as authored.
                let tint = fade(tint, opacity);
                if opacity <= 0.0 || !rect.is_positive() || !painter.clip_rect().intersects(rect) {
                    continue;
                }
                for element in &row.elements {
                    match element {
                        UiElement::Text { id, value } => {
                            let changed = ui.overrides.get(id);
                            let text = ui.text(id, value);
                            let rich = ui.rich_text(id, value);
                            let faces = self.faces(painter.ctx(), id, value, rich, &family);
                            let runs = rich.then(|| self.runs(id, &text)).flatten();
                            let color =
                                changed.and_then(|entry| entry.color).unwrap_or(value.color);
                            paint_text(
                                painter,
                                rect,
                                scale,
                                value,
                                &text,
                                runs.as_deref(),
                                &faces,
                                (color, tint),
                                (ui.direction.right_to_left, ui.text_direction()),
                            );
                        }
                        UiElement::Image { id, value } => {
                            let changed = ui.overrides.get(id);
                            let color = rgba(multiply_color(
                                changed.and_then(|entry| entry.color).unwrap_or(value.color),
                                tint,
                            ));
                            let fill = changed.and_then(|entry| entry.fill).unwrap_or(value.fill);
                            if fill <= 0.0 || color == Color32::TRANSPARENT {
                                continue;
                            }
                            let (visible, uv) = filled_rect(rect, fill, value.fill_direction);
                            if let Some(id) = value.texture.as_deref() {
                                if let Some(texture) = self.texture(painter, textures, id) {
                                    match (value.draw_as, textures.get(id)) {
                                        (UiImageDrawAs::Sliced, Some(size)) => paint_sliced(
                                            painter,
                                            texture,
                                            rect,
                                            visible,
                                            value,
                                            [size.width as f32, size.height as f32],
                                            scale,
                                            color,
                                        ),
                                        _ => {
                                            painter.image(texture, visible, uv, color);
                                        }
                                    }
                                }
                            } else {
                                painter.rect_filled(visible, 0.0, color);
                            }
                        }
                        UiElement::OnScreen { id, value } => {
                            if ui.shows_control(value) {
                                let held = navigation.and_then(|nav| nav.control_value(id));
                                crate::game_ui_navigation::on_screen::paint(
                                    painter, rect, value, held, tint,
                                );
                            }
                        }
                    }
                }
                // A toggle that is on draws its check mark over its own box Image.
                if let Some((button, toggle)) = row
                    .button
                    .as_ref()
                    .and_then(|button| Some((button, button.toggle.as_ref()?)))
                {
                    let color = rgba(multiply_color(toggle.check_color, tint));
                    if ui.toggle_on(button) == Some(true) && color != Color32::TRANSPARENT {
                        let [start, corner, end] = check_mark(rect);
                        let stroke = egui::Stroke::new(check_width(rect), color);
                        painter.line_segment([start, corner], stroke);
                        painter.line_segment([corner, end], stroke);
                    }
                }
                // A slider draws its fill and handle over its own track Image.
                if let Some((button, slider)) = row
                    .button
                    .as_ref()
                    .and_then(|button| Some((button, button.slider.as_ref()?)))
                {
                    let fraction = slider.fraction(ui.slider_value(button).unwrap_or(slider.value));
                    let (filled, _) = filled_rect(rect, fraction, slider.direction);
                    let fill = rgba(multiply_color(slider.fill_color, tint));
                    if fraction > 0.0 && fill != Color32::TRANSPARENT {
                        painter.rect_filled(filled, 0.0, fill);
                    }
                    painter.rect_filled(
                        slider_handle(rect, fraction, slider.direction, scale),
                        0.0,
                        rgba(multiply_color(slider.handle_color, tint)),
                    );
                }
                // A dropdown draws its chosen option and an arrow over its
                // own box Image.
                if let Some((button, dropdown)) = row
                    .button
                    .as_ref()
                    .and_then(|button| Some((button, button.dropdown.as_ref()?)))
                {
                    crate::game_ui_dropdown_paint::paint_caption(
                        painter, rect, scale, ui, button, dropdown, &family, tint,
                    );
                }
            }
            // An input field draws its text, or its placeholder while empty,
            // over its own background Image, with a caret while it is typed in.
            for (((row, rect), clip), opacity) in layer
                .rows
                .iter()
                .zip(&self.rects)
                .zip(&self.clips)
                .zip(&self.opacities)
            {
                if *opacity <= 0.0 {
                    continue;
                }
                let clipped;
                let painter = match clip {
                    Some(clip) => {
                        clipped = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                        &clipped
                    }
                    None => &painter,
                };
                let Some((button, field)) = row
                    .button
                    .as_ref()
                    .and_then(|button| Some((button, button.input.as_ref()?)))
                else {
                    continue;
                };
                if !rect.is_positive() || !painter.clip_rect().intersects(*rect) {
                    continue;
                }
                let typing = navigation
                    .filter(|_| ui.interactable(button))
                    .and_then(|navigation| Some((navigation, navigation.caret(&button.owner)?)));
                let text = navigation
                    .and_then(|navigation| navigation.input_text(&button.owner))
                    .or_else(|| ui.input_text(button))
                    .unwrap_or("");
                // The placeholder shows until something is typed, focused or not.
                let empty = text.is_empty();
                let (shown, color) = if empty {
                    (field.placeholder.as_str(), field.placeholder_color)
                } else {
                    (text, field.text_color)
                };
                let color = fade(color, *opacity);
                let inner = field_inner(*rect, scale);
                let family = self.font_family(painter.ctx(), &button.id, &field.font, &family);
                let font = FontId::new(field.font_size * scale, family);
                let caret = 2.0 * scale;
                let room = inner.width() - caret;
                if field.allows_newlines() {
                    let job = LayoutJob::simple(shown.to_owned(), font, rgba(color), room.max(1.0));
                    let align_right = ui.direction.right_to_left;
                    let laid = bidi_text::lay_out_field(painter.ctx(), job, align_right);
                    let selection =
                        typing.map_or_else(Default::default, |(_, (selection, _))| selection);
                    let mark = laid.field_caret_rect(selection.field_place());
                    let scroll = typing.filter(|_| !empty).map_or(0.0, |(navigation, _)| {
                        let limit = (laid.galley.rect.bottom() - inner.height()).max(0.0);
                        let previous = navigation.field_scroll(&button.owner);
                        previous
                            .max(mark.bottom() - inner.height())
                            .min(mark.top())
                            .clamp(0.0, limit)
                    });
                    let origin = inner.left_top() - vec2(0.0, scroll);
                    let clipped = painter.with_clip_rect(inner.intersect(painter.clip_rect()));
                    if !selection.is_empty() {
                        for part in laid.field_selection(selection.range(), caret) {
                            clipped.rect_filled(
                                part.translate(origin.to_vec2()),
                                0.0,
                                rgba(fade(SELECTION, *opacity)),
                            );
                        }
                    }
                    clipped.galley(origin, Arc::clone(&laid.galley), rgba(color));
                    if typing.is_some_and(|(_, (_, lit))| lit) {
                        let x = if empty && (align_right || laid.is_right_to_left()) {
                            room.floor()
                        } else {
                            mark.left()
                        };
                        let start = vec2(x.clamp(0.0, room.max(0.0)), mark.top());
                        clipped.rect_filled(
                            Rect::from_min_size(origin + start, vec2(caret, mark.height())),
                            0.0,
                            rgba(fade(field.text_color, *opacity)),
                        );
                    }
                    if let Some(navigation) = navigation {
                        navigation.place_field(
                            &button.owner,
                            crate::game_ui_navigation::FieldView {
                                laid,
                                origin,
                                scroll,
                                password_dot: None,
                            },
                        );
                    }
                    continue;
                }
                let password = field.content_type == UiInputContentType::Password;
                let (font, mask) = if password && !empty {
                    let (font, dot) = password::font_and_dot(painter.ctx(), font);
                    (font, Some((password::Dots::new(text), dot)))
                } else {
                    (font, None)
                };
                let shown = mask
                    .as_ref()
                    .map_or_else(|| shown.to_owned(), |(dots, dot)| dots.shown(*dot));
                let job = LayoutJob::simple(shown, font, rgba(color), f32::INFINITY);
                let laid = bidi_text::lay_out_line(painter.ctx(), job);
                let size = laid.galley.size();
                let shown_byte = |at| {
                    mask.as_ref()
                        .map_or(at, |(dots, dot)| dots.shown_byte(at, *dot))
                };
                let x_of = |at: bidi_text::Caret| {
                    laid.caret_x(bidi_text::Caret {
                        at: shown_byte(at.at),
                        before: mask.is_none() && at.before,
                    })
                };
                // A right-to-left language, or text, starts at the right.
                let slack = if !password && (ui.direction.right_to_left || laid.is_right_to_left())
                {
                    (room - size.x).max(0.0)
                } else {
                    0.0
                };
                let scroll = match typing {
                    // While typed in, the view moves only as far as it must
                    // to keep the caret in sight, and no further than the end.
                    Some((navigation, (selection, _))) if !empty => {
                        let at = x_of(selection.place());
                        let scroll = navigation.field_scroll(&button.owner);
                        let scroll = scroll.max(at - room).min(at);
                        scroll.min(size.x - room).max(0.0)
                    }
                    Some(_) => 0.0,
                    // Otherwise a text too long for the box shows its end,
                    // which is its left for one that starts at the right.
                    None if !password && laid.is_right_to_left() => 0.0,
                    None => (size.x - room).max(0.0),
                };
                let left = inner.left() + slack - scroll;
                let origin = egui::pos2(left, inner.center().y - size.y * 0.5);
                let clipped = painter.with_clip_rect(inner.intersect(painter.clip_rect()));
                let height = field.font_size * scale;
                let line = |from: f32, width: f32| {
                    Rect::from_min_size(
                        egui::pos2(from, inner.center().y - height * 0.5),
                        vec2(width, height),
                    )
                };
                if let Some((_, (selection, _))) = typing.filter(|_| !empty) {
                    let range = selection.range();
                    let parts = if range.is_empty() {
                        Vec::new()
                    } else {
                        laid.selected(shown_byte(range.start)..shown_byte(range.end))
                    };
                    for [from, to] in parts {
                        clipped.rect_filled(
                            line(left + from, to - from),
                            0.0,
                            rgba(fade(SELECTION, *opacity)),
                        );
                    }
                }
                clipped.galley(origin, Arc::clone(&laid.galley), rgba(color));
                if let Some((selection, true)) = typing.map(|(_, caret)| caret) {
                    // Before the placeholder, else at the caret.
                    let at = if !empty {
                        x_of(selection.place())
                    } else if slack > 0.0 {
                        size.x
                    } else {
                        0.0
                    };
                    clipped.rect_filled(
                        line(left + at, caret),
                        0.0,
                        rgba(fade(field.text_color, *opacity)),
                    );
                }
                // Where a press finds a gap in the text, and where the view
                // starts when the field takes focus.
                if let Some(navigation) = navigation {
                    navigation.place_field(
                        &button.owner,
                        crate::game_ui_navigation::FieldView {
                            laid,
                            origin,
                            scroll,
                            password_dot: mask.map(|(_, dot)| dot),
                        },
                    );
                }
            }
            // A scrolling group shows where it is with a thin bar on its
            // trailing edge, when there is something to scroll.
            for (((row, rect), clip), opacity) in layer
                .rows
                .iter()
                .zip(&self.rects)
                .zip(&self.clips)
                .zip(&self.opacities)
            {
                let Some((scroll, (bar, thick))) = row.scroll.as_ref().and_then(|scroll| {
                    Some((
                        scroll,
                        scroll_bar(scroll, *rect, scale, position(scroll, *rect))?,
                    ))
                }) else {
                    continue;
                };
                let (hovered, pressed) = navigation.map_or((false, false), |navigation| {
                    navigation.thumb_state(&scroll.id)
                });
                // Within the group's own box, and whatever clips the group.
                let bounds = clip.map_or(*rect, |clip| rect.intersect(clip));
                painter
                    .with_clip_rect(bounds.intersect(painter.clip_rect()))
                    .rect_filled(
                        bar,
                        thick * 0.5,
                        scroll_thumb_color(hovered, pressed).gamma_multiply(*opacity),
                    );
            }
            if let Some(navigation) = navigation {
                for ((row, rect), clip) in layer.rows.iter().zip(&self.rects).zip(&self.clips) {
                    let clipped;
                    let painter = match clip {
                        Some(clip) => {
                            clipped = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
                            &clipped
                        }
                        None => &painter,
                    };
                    if rect.is_positive()
                        && row.button.as_ref().is_some_and(|button| {
                            ui.interactable(button) && navigation.focused(button)
                        })
                    {
                        // Inside the control when a viewport clips it, so
                        // the ring of an item at the list's edge is whole.
                        let kind = if clip.is_some() {
                            egui::StrokeKind::Inside
                        } else {
                            egui::StrokeKind::Outside
                        };
                        painter.rect_stroke(
                            *rect,
                            2.0,
                            egui::Stroke::new(4.0, Color32::BLACK),
                            kind,
                        );
                        painter.rect_stroke(
                            *rect,
                            2.0,
                            egui::Stroke::new(2.0, Color32::WHITE),
                            kind,
                        );
                    }
                }
                // The open list of a Dropdown draws over every row of its
                // Canvas and is clipped only by the Game content.
                for ((row, rect), opacity) in
                    layer.rows.iter().zip(&self.rects).zip(&self.opacities)
                {
                    let Some((button, dropdown)) = row
                        .button
                        .as_ref()
                        .and_then(|button| Some((button, button.dropdown.as_ref()?)))
                    else {
                        continue;
                    };
                    let Some(list) = navigation.open_list(&button.owner) else {
                        continue;
                    };
                    // The tints of the controls above it; not its own state tint.
                    let tint = row
                        .parent
                        .and_then(|parent| self.tints.get(parent).copied())
                        .unwrap_or([1.0; 4]);
                    let tint = fade(tint, *opacity);
                    crate::game_ui_dropdown_paint::paint_list(
                        &painter, *rect, screen, scale, ui, button, dropdown, &family, tint, list,
                    );
                }
            }
        }
    }

    /// The family a Text or Input Field draws with: its Font's own, or the
    /// default with one warning naming it when its Font is not in the list.
    fn font_family(
        &self,
        ctx: &egui::Context,
        id: &str,
        font: &str,
        default: &egui::FontFamily,
    ) -> egui::FontFamily {
        if font.is_empty() {
            return default.clone();
        }
        if let Some(family) = self.fonts.family_for(ctx, font) {
            return family;
        }
        if self
            .missing_fonts
            .borrow_mut()
            .insert((id.to_owned(), font.to_owned()))
        {
            log::warn!(
                target: "rot_game_ui",
                "{id} uses the font {font}, which is not in the Game Fonts list; \
                 it draws with the default font"
            );
        }
        default.clone()
    }

    /// Texts and Input Fields warned about for a Font not in the list: the
    /// component ID and the path.
    pub fn missing_fonts(&self) -> Vec<(String, String)> {
        let mut missing: Vec<_> = self.missing_fonts.borrow().iter().cloned().collect();
        missing.sort();
        missing
    }

    fn retain_textures(&mut self, ui: &UiFrame, textures: &TextureMap) {
        if self
            .plan
            .as_ref()
            .is_some_and(|plan| plan.as_ptr() == Arc::as_ptr(&ui.plan))
        {
            self.textures.retain(|id, (weak, _)| {
                textures
                    .get(id)
                    .is_some_and(|texture| Arc::as_ptr(texture) == weak.as_ptr())
            });
            return;
        }
        let in_use: HashSet<_> = ui
            .plan
            .layers
            .iter()
            .flat_map(|layer| &layer.rows)
            .flat_map(|row| &row.elements)
            .filter_map(|element| match element {
                UiElement::Image { value, .. } => value.texture.as_deref(),
                UiElement::Text { .. } | UiElement::OnScreen { .. } => None,
            })
            .collect();
        self.textures.retain(|id, _| in_use.contains(id.as_str()));
        self.plan = Some(Arc::downgrade(&ui.plan));
    }

    fn texture(
        &mut self,
        painter: &Painter,
        textures: &TextureMap,
        id: &str,
    ) -> Option<egui::TextureId> {
        let texture = textures.get(id)?;
        if texture.role != rot_assets::TextureRole::BaseColor {
            return None;
        }
        if let Some((old, handle)) = self.textures.get(id) {
            if old.as_ptr() == Arc::as_ptr(texture) {
                return Some(handle.id());
            }
        }
        let limit = painter.ctx().input(|input| input.max_texture_side);
        let mip = texture
            .mips
            .iter()
            .find(|mip| mip.width as usize <= limit && mip.height as usize <= limit)?;
        let rgba = rot_assets::display_rgba8(texture.format, mip)?;
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [mip.width as usize, mip.height as usize],
            &rgba,
        );
        // A UI image always clamps; its texture chooses the filter.
        let options = if texture.sampling.filter == rot_assets::TextureFilterMode::Pixel {
            egui::TextureOptions::NEAREST
        } else {
            egui::TextureOptions::LINEAR
        };
        let handle = painter.ctx().load_texture(id, image, options);
        let texture_id = handle.id();
        self.textures
            .insert(id.into(), (Arc::downgrade(texture), handle));
        Some(texture_id)
    }
}

/// The rectangle a row cuts its children to, before what clips the row: a
/// scrolling group's viewport, else its own rectangle when Clip Children
/// is on. None when its children are not cut.
pub(crate) fn cut_for_children(ui: &UiFrame, row: &UiRow, rect: Rect, scale: f32) -> Option<Rect> {
    match &row.scroll {
        Some(scroll) => Some(scroll_view(scroll, rect, scale, 0.0).0),
        None => ui.clips_children(row).then_some(rect),
    }
}

pub fn game_ui_viewport(rect: Rect, dpi: f32, aspect: f32) -> Rect {
    rot_render::transform_camera_viewport(rect, dpi, aspect).map_or(rect, |(content, _)| content)
}

/// A scrolling group's viewport, how far its children shift for a scroll
/// position in reference units, and the farthest that position can go.
pub(crate) fn scroll_view(
    scroll: &rot_scene::game_ui::UiScroll,
    rect: Rect,
    scale: f32,
    position: f32,
) -> (Rect, egui::Vec2, f32) {
    let [left, top, right, bottom] = scroll.padding.map(|side| side * scale);
    let viewport = Rect::from_min_max(
        pos2(rect.left() + left, rect.top() + top),
        pos2(rect.right() - right, rect.bottom() - bottom),
    );
    let length = if scroll.horizontal {
        viewport.width()
    } else {
        viewport.height()
    };
    let limit = scroll.limit(length.max(0.0) / scale);
    let moved = position.clamp(0.0, limit) * scale;
    let shift = if scroll.horizontal {
        vec2(if scroll.mirrored { moved } else { -moved }, 0.0)
    } else {
        vec2(0.0, -moved)
    };
    (viewport, shift, limit)
}

/// The position bar of a scrolling group and its thickness, or nothing
/// when everything fits. It sits in the trailing padding when that has
/// room, clear of the children; otherwise over the viewport's edge.
pub(crate) fn scroll_bar(
    scroll: &rot_scene::game_ui::UiScroll,
    rect: Rect,
    scale: f32,
    position: f32,
) -> Option<(Rect, f32)> {
    let (viewport, shift, limit) = scroll_view(scroll, rect, scale, position);
    if limit <= 0.0 || !viewport.is_positive() {
        return None;
    }
    let thick = 4.0 * scale;
    let (length, moved, padding) = if scroll.horizontal {
        (viewport.width(), shift.x.abs(), scroll.padding[3] * scale)
    } else {
        let trailing = if scroll.mirrored { 0 } else { 2 };
        (
            viewport.height(),
            -shift.y,
            scroll.padding[trailing] * scale,
        )
    };
    let thumb = (length * length / (length + limit * scale)).max(thick * 2.0);
    let start = (length - thumb) * moved / (limit * scale);
    // Past the viewport's trailing edge by this much: centred in the padding
    // when it fits there with a unit to spare each side, else just inside.
    let across = if padding >= rot_scene::game_ui::UiLayout::SCROLL_BAR_SPACE * scale {
        (padding - thick) * 0.5
    } else {
        -thick
    };
    let bar = if scroll.horizontal {
        Rect::from_min_size(
            pos2(
                if scroll.mirrored {
                    viewport.right() - start - thumb
                } else {
                    viewport.left() + start
                },
                viewport.bottom() + across,
            ),
            vec2(thumb, thick),
        )
    } else {
        Rect::from_min_size(
            pos2(
                if scroll.mirrored {
                    viewport.left() - across - thick
                } else {
                    viewport.right() + across
                },
                viewport.top() + start,
            ),
            vec2(thick, thumb),
        )
    };
    Some((bar, thick))
}

/// The bar's colour: its own translucent white, lighter while the pointer
/// is over the thumb and lighter again while the thumb is held.
pub(crate) fn scroll_thumb_color(hovered: bool, pressed: bool) -> Color32 {
    Color32::from_white_alpha(if pressed {
        240
    } else if hovered {
        190
    } else {
        140
    })
}

/// Where a press reaches a scrolling group's bar, and how long its thumb
/// is: the bar's whole track, at least `SCROLL_GRAB` reference units
/// across, kept inside the group. Nothing when everything fits.
pub(crate) fn scroll_bar_zone(
    scroll: &rot_scene::game_ui::UiScroll,
    rect: Rect,
    scale: f32,
) -> Option<(Rect, f32)> {
    let (bar, thick) = scroll_bar(scroll, rect, scale, 0.0)?;
    let viewport = scroll_view(scroll, rect, scale, 0.0).0;
    let width = (SCROLL_GRAB * scale).max(thick);
    if scroll.horizontal {
        let top = (bar.center().y - width * 0.5)
            .min(rect.bottom() - width)
            .max(rect.top());
        Some((
            Rect::from_min_max(
                pos2(viewport.left(), top),
                pos2(viewport.right(), top + width),
            ),
            bar.width(),
        ))
    } else {
        let left = (bar.center().x - width * 0.5)
            .min(rect.right() - width)
            .max(rect.left());
        Some((
            Rect::from_min_max(
                pos2(left, viewport.top()),
                pos2(left + width, viewport.bottom()),
            ),
            bar.height(),
        ))
    }
}

/// How wide a scroll bar is to the pointer, in reference units.
const SCROLL_GRAB: f32 = 12.0;

/// A row whose Text or Image a script placed with `set_screen_position`:
/// its rectangle keeps its size and is centred on that pixel of `screen`.
pub(crate) fn placed_rect(
    ui: &UiFrame,
    elements: &[UiElement],
    screen: Rect,
    rect: Rect,
    pixels_per_point: f32,
) -> Rect {
    elements
        .iter()
        .find_map(|element| ui.overrides.get(element.id())?.position)
        .map_or(rect, |[x, y]| {
            Rect::from_center_size(
                screen.min + vec2(x, y) / pixels_per_point.max(f32::MIN_POSITIVE),
                rect.size(),
            )
        })
}

pub(crate) fn resolve_rect(parent: Rect, rect: &UiRect, scale: f32) -> Rect {
    let x = |anchor, offset| parent.left() + parent.width() * anchor + offset * scale;
    let y = |anchor, offset| parent.bottom() - parent.height() * anchor - offset * scale;
    Rect::from_min_max(
        pos2(
            x(rect.anchor_min[0], rect.offset_min[0]),
            y(rect.anchor_max[1], rect.offset_max[1]),
        ),
        pos2(
            x(rect.anchor_max[0], rect.offset_max[0]),
            y(rect.anchor_min[1], rect.offset_min[1]),
        ),
    )
}

/// A Sliced Image as one mesh of up to nine quads, cut to the part its
/// fill shows. Corners are their texture size times the Canvas scale.
#[allow(clippy::too_many_arguments)]
fn paint_sliced(
    painter: &Painter,
    texture: egui::TextureId,
    rect: Rect,
    visible: Rect,
    image: &UiImage,
    size: [f32; 2],
    scale: f32,
    color: Color32,
) {
    let quads = crate::game_ui_sliced::sliced_quads(
        rect,
        image.border,
        size,
        scale,
        image.fill_center,
        visible,
    );
    if quads.is_empty() {
        return;
    }
    let mut mesh = egui::Mesh::with_texture(texture);
    for (quad, uv) in quads {
        mesh.add_rect_with_uv(quad, uv, color);
    }
    painter.add(egui::Shape::mesh(mesh));
}

fn filled_rect(rect: Rect, fill: f32, direction: UiFillDirection) -> (Rect, Rect) {
    let uv = match direction {
        UiFillDirection::Left => Rect::from_min_max(pos2(1.0 - fill, 0.0), pos2(1.0, 1.0)),
        UiFillDirection::Right => Rect::from_min_max(Pos2::ZERO, pos2(fill, 1.0)),
        UiFillDirection::Up => Rect::from_min_max(pos2(0.0, 1.0 - fill), pos2(1.0, 1.0)),
        UiFillDirection::Down => Rect::from_min_max(Pos2::ZERO, pos2(1.0, fill)),
    };
    let project = |p: Pos2| rect.min + p.to_vec2() * rect.size();
    (Rect::from_min_max(project(uv.min), project(uv.max)), uv)
}

/// The three points of a toggle's check mark inside its box: the short
/// stroke runs down to the corner, the long one up from it.
pub(crate) fn check_mark(rect: Rect) -> [Pos2; 3] {
    let at = |x: f32, y: f32| rect.min + egui::vec2(rect.width() * x, rect.height() * y);
    [at(0.22, 0.52), at(0.42, 0.72), at(0.78, 0.28)]
}

/// How thick the check mark is drawn: a seventh of the box's shorter side.
pub(crate) fn check_width(rect: Rect) -> f32 {
    (rect.width().min(rect.height()) / 7.0).max(1.0)
}

/// The handle: 12 reference pixels along the slider, centered on the value
/// and kept inside the track.
pub(crate) fn slider_handle(
    rect: Rect,
    fraction: f32,
    direction: UiFillDirection,
    scale: f32,
) -> Rect {
    let horizontal = matches!(direction, UiFillDirection::Left | UiFillDirection::Right);
    let length = if horizontal {
        rect.width()
    } else {
        rect.height()
    };
    let size = (SLIDER_HANDLE * scale).min(length);
    let along = match direction {
        UiFillDirection::Right | UiFillDirection::Down => fraction,
        UiFillDirection::Left | UiFillDirection::Up => 1.0 - fraction,
    };
    let start = (along * length - size * 0.5).clamp(0.0, length - size);
    if horizontal {
        Rect::from_min_size(
            pos2(rect.left() + start, rect.top()),
            egui::vec2(size, rect.height()),
        )
    } else {
        Rect::from_min_size(
            pos2(rect.left(), rect.top() + start),
            egui::vec2(rect.width(), size),
        )
    }
}

const SLIDER_HANDLE: f32 = 12.0;

pub(crate) fn field_inner(rect: Rect, scale: f32) -> Rect {
    rect.shrink2(vec2(6.0 * scale, 0.0))
}

/// A color with its alpha times `opacity`; unchanged at 1.
pub(crate) fn fade(color: [f32; 4], opacity: f32) -> [f32; 4] {
    if opacity >= 1.0 {
        return color;
    }
    [color[0], color[1], color[2], color[3] * opacity.max(0.0)]
}

pub(crate) fn multiply_color(color: [f32; 4], tint: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|channel| color[channel] * tint[channel])
}

/// The tint behind selected Input Field text: Unity's default selection colour.
pub(crate) const SELECTION: [f32; 4] = [168.0 / 255.0, 206.0 / 255.0, 1.0, 192.0 / 255.0];

/// Paint a Timeline's screen fade over `picture`, the whole game picture.
/// Call it after the Game UI and the HUD so it covers them; nothing is
/// painted while the picture is clear.
pub fn paint_screen_fade(painter: &Painter, picture: Rect, fade: Option<[f32; 4]>) {
    let Some(fade) = fade.filter(|fade| fade[3] > 0.0) else {
        return;
    };
    painter.rect_filled(picture, 0.0, rgba(fade.map(|v| v.clamp(0.0, 1.0))));
}

pub(crate) fn rgba(value: [f32; 4]) -> Color32 {
    let [r, g, b, a] = value.map(|v| (v * 255.0).round() as u8);
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// A Text in its rectangle: one style, or a Rich Text's runs. A fitted
/// Text sits inside its padding, and one whose width fits is not wrapped.
#[allow(clippy::too_many_arguments)]
fn paint_text(
    painter: &Painter,
    rect: Rect,
    scale: f32,
    style: &UiText,
    text: &str,
    runs: Option<&[rot_scene::game_ui::rich::UiRun]>,
    faces: &crate::game_ui_text::Faces,
    (color, tint): ([f32; 4], [f32; 4]),
    (right_to_left, direction): (bool, TextDirection),
) {
    let plain = rgba(multiply_color(color, tint));
    let hidden = match runs {
        Some(_) => tint[3] <= 0.0,
        None => plain == Color32::TRANSPARENT,
    };
    if text.is_empty() || hidden {
        return;
    }
    let clip = rect;
    let rect = if style.fits() {
        rect.shrink2(vec2(style.fit_padding[0], style.fit_padding[1]) * scale)
    } else {
        rect
    };
    let width = if style.wrap && !style.fit_width {
        rect.width()
    } else {
        f32::INFINITY
    };
    let job = crate::game_ui_text::layout_job(
        right_to_left,
        style,
        text,
        runs,
        faces,
        scale,
        width,
        color,
        tint,
    );
    let align = job.halign;
    let galley = bidi_text::lay_out(painter.ctx(), job, direction).galley;
    let offset = |free, align| match align {
        Align::Min => 0.0,
        Align::Center => free * 0.5,
        Align::Max => free,
    };
    let y = match style.align_y {
        UiAlignY::Top => Align::Min,
        UiAlignY::Center => Align::Center,
        UiAlignY::Bottom => Align::Max,
    };
    let free = rect.size() - galley.size();
    let position =
        rect.min + vec2(offset(free.x, align), offset(free.y, y)) - galley.rect.min.to_vec2();
    painter
        .with_clip_rect(clip.intersect(painter.clip_rect()))
        .galley(position, galley, plain);
}

#[cfg(test)]
mod tests {
    use super::*;
    use rot_scene::game_ui::{UiDrawPlan, UiImage, UiLayer, UiRow};
    use std::hint::black_box;
    use std::time::Instant;

    fn rect(min: [f32; 2], max: [f32; 2]) -> Rect {
        Rect::from_min_max(Pos2::from(min), Pos2::from(max))
    }

    #[test]
    fn point_stretch_nested_and_resolution_scaling_are_consistent() {
        let top_right = UiRect::anchored([1.0, 1.0], [1.0, 1.0], [-220.0, -70.0], [-20.0, -20.0]);
        let stretch = UiRect::anchored([0.0, 0.0], [1.0, 1.0], [20.0, 30.0], [-35.0, -45.0]);
        let centered = UiRect::anchored([0.5, 0.5], [0.5, 0.5], [-30.0, -12.0], [30.0, 12.0]);
        for (width, height) in [
            (1280.0, 720.0),
            (960.0, 720.0),
            (2560.0, 1440.0),
            (1920.0, 1440.0),
        ] {
            let screen = rect([0.0, 0.0], [width, height]);
            let scale = height / 1080.0;
            let point = resolve_rect(screen, &top_right, scale);
            assert!((point.right() - (width - 20.0 * scale)).abs() < 0.001);
            assert!((point.top() - 20.0 * scale).abs() < 0.001);
            assert!((point.size() - vec2(200.0, 50.0) * scale).length() < 0.001);

            let bounds = resolve_rect(screen, &stretch, scale);
            assert_eq!(
                bounds,
                rect(
                    [20.0 * scale, 45.0 * scale],
                    [width - 35.0 * scale, height - 30.0 * scale]
                )
            );
            let child = resolve_rect(bounds, &top_right, scale);
            let grandchild = resolve_rect(child, &centered, scale);
            assert!((grandchild.center() - child.center()).length() < 0.001);
            assert!((grandchild.size() - vec2(60.0, 24.0) * scale).length() < 0.001);
            assert!((child.right() - (bounds.right() - 20.0 * scale)).abs() < 0.001);
        }
    }

    #[test]
    fn image_fill_crops_uvs_and_geometry_from_the_same_edge() {
        let area = rect([100.0, 100.0], [200.0, 160.0]);
        for (direction, expected, expected_uv) in [
            (
                UiFillDirection::Left,
                rect([175.0, 100.0], [200.0, 160.0]),
                rect([0.75, 0.0], [1.0, 1.0]),
            ),
            (
                UiFillDirection::Right,
                rect([100.0, 100.0], [125.0, 160.0]),
                rect([0.0, 0.0], [0.25, 1.0]),
            ),
            (
                UiFillDirection::Up,
                rect([100.0, 145.0], [200.0, 160.0]),
                rect([0.0, 0.75], [1.0, 1.0]),
            ),
            (
                UiFillDirection::Down,
                rect([100.0, 100.0], [200.0, 115.0]),
                rect([0.0, 0.0], [1.0, 0.25]),
            ),
        ] {
            assert_eq!(filled_rect(area, 0.25, direction), (expected, expected_uv));
        }
    }

    #[test]
    fn stopped_canvas_capture_uses_the_painted_rows_and_clips() {
        use rot_scene::component_scene::{
            Component, ComponentInstance, ComponentScene, ObjectNode,
        };
        use rot_scene::game_ui::{UiCanvas, UiLayout};
        use rot_scene::{ComponentDrawPlan, Scene, Session};

        let object = |id: &str, parent: Option<&str>, enabled, parts: Vec<Component>| ObjectNode {
            id: id.into(),
            name: id.into(),
            parent: parent.map(str::to_owned),
            enabled,
            transform: Default::default(),
            tags: Vec::new(),
            layer: 0,
            layer_generation: 0,
            components: parts
                .into_iter()
                .enumerate()
                .map(|(index, kind)| ComponentInstance {
                    id: format!("{id}-{index}"),
                    enabled: true,
                    kind,
                })
                .collect(),
        };
        let scene = Session::new(Scene::empty("capture")).unwrap();
        let mut scene = ComponentScene::from_legacy(&scene).unwrap();
        let at = |min, max| UiRect::anchored([0.0, 1.0], [0.0, 1.0], min, max);
        let card_rect = at([20.0, -120.0], [220.0, -20.0]);
        let image = |color| {
            Component::UiImage(UiImage {
                color,
                ..Default::default()
            })
        };
        let canvas = |sort_order| {
            Component::UiCanvas(UiCanvas {
                sort_order,
                reference_height: 200.0,
                ..Default::default()
            })
        };
        scene.objects = vec![
            object("front", None, true, vec![canvas(5)]),
            object("back", None, true, vec![canvas(-5)]),
            object(
                "backdrop",
                Some("back"),
                true,
                vec![
                    Component::UiRect(card_rect.clone()),
                    image([0.0, 0.0, 1.0, 1.0]),
                ],
            ),
            object(
                "card",
                Some("front"),
                true,
                vec![
                    Component::UiRect(card_rect.clone()),
                    image([1.0, 0.0, 0.0, 1.0]),
                ],
            ),
            object(
                "label",
                Some("card"),
                true,
                vec![
                    Component::UiRect(at([20.0, -42.0], [100.0, -12.0])),
                    Component::UiText(UiText {
                        text: "Status".into(),
                        ..Default::default()
                    }),
                ],
            ),
            object(
                "empty",
                Some("card"),
                true,
                vec![Component::UiRect(at([0.0, -100.0], [180.0, 0.0]))],
            ),
            object(
                "disabled",
                Some("front"),
                false,
                vec![
                    Component::UiRect(card_rect.clone()),
                    image([0.0, 1.0, 0.0, 1.0]),
                ],
            ),
            object(
                "layout",
                Some("front"),
                true,
                vec![
                    Component::UiRect(at([20.0, -200.0], [220.0, -130.0])),
                    Component::UiLayout(UiLayout {
                        scroll: true,
                        padding: [10.0; 4],
                        ..Default::default()
                    }),
                ],
            ),
            object("folder", Some("layout"), true, Vec::new()),
            object(
                "child",
                Some("folder"),
                true,
                vec![
                    Component::UiRect(at([0.0, -100.0], [80.0, 0.0])),
                    image([0.0, 0.0, 1.0, 1.0]),
                ],
            ),
        ];
        let frame = ComponentDrawPlan::build_initial_frame(&scene, 0, &Default::default()).unwrap();
        let frame = frame.ui().unwrap();
        let display = rect([0.0, 0.0], [200.0, 120.0]);
        let content = rect([20.0, 10.0], [180.0, 110.0]);
        let paint_clip = rect([32.0, 0.0], [175.0, 120.0]);
        let ctx = egui::Context::default();
        let mut painter = GameUiPainter::default();
        let textures = TextureMap::new();
        let mut draw =
            |frame: &UiFrame, design: Option<(&mut CanvasGeometry, Option<(usize, &UiRect)>)>| {
                let mut design = design;
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(display),
                        ..Default::default()
                    },
                    |ui| {
                        let layer = ui
                            .ctx()
                            .layer_painter(egui::LayerId::background())
                            .with_clip_rect(paint_clip);
                        if let Some((geometry, draft)) = design.as_mut() {
                            painter
                                .paint_design(&layer, content, frame, &textures, *draft, geometry);
                        } else {
                            painter.paint(&layer, content, frame, &textures);
                        }
                    },
                );
                output.textures_delta.clear();
                output
            };
        let mut geometry = CanvasGeometry::default();
        let ordinary = draw(frame, None);
        let design = draw(frame, Some((&mut geometry, None)));
        assert_eq!(ordinary.shapes, design.shapes);
        assert_eq!(
            geometry
                .rows
                .iter()
                .map(|row| row.owner_index)
                .collect::<Vec<_>>(),
            [2, 3, 4, 5, 7, 9]
        );

        let pick = |geometry: &CanvasGeometry, at| geometry.pick(at).map(|row| row.owner_index);
        assert_eq!(
            pick(&geometry, pos2(100.0, 50.0)),
            Some(3),
            "front canvas over the back; empty rect does not claim the click"
        );
        assert_eq!(
            pick(&geometry, pos2(50.0, 30.0)),
            Some(4),
            "text-only child"
        );
        assert_eq!(pick(&geometry, pos2(31.0, 22.0)), None, "pane clipping");
        assert_eq!(pick(&geometry, pos2(18.0, 30.0)), None, "letterbox");
        assert!(!geometry.row(5).unwrap().pickable);
        let driven = *geometry.row(9).unwrap();
        assert_eq!(
            driven.layout_parent,
            Some(7),
            "placing group through a Rect-less folder"
        );
        assert_eq!(driven.rect, rect([35.0, 80.0], [125.0, 130.0]));
        assert_eq!(driven.clip, rect([35.0, 80.0], [125.0, 105.0]));
        assert_eq!(pick(&geometry, pos2(50.0, 103.0)), Some(9));
        assert_eq!(pick(&geometry, pos2(50.0, 108.0)), None);

        let card = *geometry.row(3).unwrap();
        let label = *geometry.row(4).unwrap();
        assert_eq!(card.scale, 0.5);
        let moved = at([40.0, -130.0], [240.0, -30.0]);
        let output = draw(frame, Some((&mut geometry, Some((3, &moved)))));
        let delta = vec2(10.0, 5.0);
        let new_card = geometry.row(3).unwrap().rect;
        assert_eq!(new_card, card.rect.translate(delta));
        assert_eq!(geometry.row(4).unwrap().rect, label.rect.translate(delta));
        assert!(output.shapes.iter().any(|shape| matches!(
            &shape.shape, egui::Shape::Rect(shape) if shape.rect == new_card && shape.fill == Color32::RED
        )));

        draw(frame, Some((&mut geometry, Some((9, &moved)))));
        assert_eq!(
            geometry.row(9).unwrap(),
            &driven,
            "layout controls the draft row"
        );
        assert_eq!(
            geometry.row(3).unwrap().rect,
            card.rect,
            "fresh capture clears the last draft"
        );

        let scroll = frame.scroll("layout").unwrap();
        let mut scrolled = frame.clone();
        Arc::make_mut(&mut scrolled.overrides)
            .entry(scroll.component.clone())
            .or_default()
            .value = Some(1.0);
        assert!(
            draw(&scrolled, None).shapes.iter().any(|shape| matches!(
                &shape.shape, egui::Shape::Rect(shape)
                    if shape.rect == driven.rect.translate(vec2(0.0, -25.0))
                        && shape.fill == Color32::BLUE
            )),
            "a passive capture paints the committed scroll position"
        );
    }

    #[test]
    #[ignore = "release timing probe"]
    fn bench_500_canvas_layout_and_paint() {
        bench_500_canvas::<false>();
    }

    #[test]
    #[ignore = "release timing probe"]
    fn bench_500_canvas_design_layout_and_paint() {
        bench_500_canvas::<true>();
    }

    fn bench_500_canvas<const DESIGN: bool>() {
        let display = rect([0.0, 0.0], [1920.0, 1080.0]);
        let rows = (0..500)
            .map(|i| {
                let x = ((i % 25) * 74) as f32;
                let y = -((i / 25) as f32) * 49.0;
                let id = format!("widget-{i}");
                let element = if i % 2 == 0 {
                    UiElement::Text {
                        id,
                        value: UiText {
                            text: format!("UI {i:03}"),
                            font_size: 15.0,
                            ..UiText::default()
                        },
                    }
                } else {
                    UiElement::Image {
                        id,
                        value: UiImage {
                            texture: (i % 4 == 1).then(|| "pixel".into()),
                            fill: 0.67,
                            ..UiImage::default()
                        },
                    }
                };
                UiRow {
                    owner_index: i,
                    rect_id: String::new(),
                    layout_controlled: false,
                    scroll: None,
                    clip: None,
                    parent: None,
                    rect: Some(UiRect::anchored(
                        [0.0, 1.0],
                        [0.0, 1.0],
                        [x, y - 44.0],
                        [x + 70.0, y],
                    )),
                    elements: vec![element],
                    button: None,
                    mirrored: false,
                }
            })
            .collect();
        let frame = UiFrame {
            plan: Arc::new(UiDrawPlan {
                has_buttons: false,
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "benchmark".into(),
                    order: 0,
                    reference_height: 1080.0,
                    rows,
                    mirror: false,
                }],
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
        };
        let textures = TextureMap::from([(
            "pixel".into(),
            Arc::new(rot_assets::Texture {
                sampling: Default::default(),
                role: rot_assets::TextureRole::BaseColor,
                format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
                width: 1,
                height: 1,
                mips: vec![rot_assets::TextureMip {
                    width: 1,
                    height: 1,
                    bytes: vec![255; 4],
                }],
            }),
        )]);
        let ctx = egui::Context::default();
        let mut painter = GameUiPainter::default();
        let mut geometry = CanvasGeometry::default();
        let mut paint_samples = Vec::new();
        let mut all_samples = Vec::new();
        for i in 0..260 {
            let mut elapsed = 0.0;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(display),
                    ..Default::default()
                },
                |ui| {
                    let painter_layer = ui.ctx().layer_painter(egui::LayerId::background());
                    let start = Instant::now();
                    if DESIGN {
                        painter.paint_design(
                            &painter_layer,
                            display,
                            black_box(&frame),
                            &textures,
                            None,
                            &mut geometry,
                        );
                    } else {
                        painter.paint(&painter_layer, display, black_box(&frame), &textures);
                    }
                    elapsed = start.elapsed().as_secs_f64();
                },
            );
            assert_eq!(output.shapes.len(), 500);
            if DESIGN {
                assert_eq!(geometry.rows.len(), 500);
                black_box(&geometry);
            }
            let start = Instant::now();
            black_box(ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point));
            let total = elapsed + start.elapsed().as_secs_f64();
            output.textures_delta.clear();
            if i >= 20 {
                paint_samples.push(elapsed * 1e3);
                all_samples.push(total * 1e3);
            }
        }
        paint_samples.sort_by(f64::total_cmp);
        all_samples.sort_by(f64::total_cmp);
        let p95 = paint_samples.len() * 95 / 100;
        let mode = if DESIGN { " with design capture" } else { "" };
        println!("500 elements{mode}, layout+paint p50 {:.3} ms p95 {:.3} ms. With tessellation p50 {:.3} ms p95 {:.3} ms.",
            paint_samples[paint_samples.len()/2], paint_samples[p95], all_samples[all_samples.len()/2], all_samples[p95]);
        assert!(
            all_samples[p95] < 0.5,
            "Canvas layout, paint and tessellation exceeded 0.5 ms at p95"
        );
    }

    fn texture_map(id: &str, width: u32, height: u32) -> TextureMap {
        TextureMap::from([(
            id.into(),
            Arc::new(rot_assets::Texture {
                sampling: Default::default(),
                role: rot_assets::TextureRole::BaseColor,
                format: rot_assets::TextureFormat::for_role(rot_assets::TextureRole::BaseColor),
                width,
                height,
                mips: vec![rot_assets::TextureMip {
                    width,
                    height,
                    bytes: vec![255; (width * height * 4) as usize],
                }],
            }),
        )])
    }

    /// One Image row filling a 200 by 100 Canvas of reference height 50, so
    /// one reference unit is two points. Returns the painted shapes.
    fn paint_image(image: UiImage, textures: &TextureMap) -> Vec<egui::epaint::ClippedShape> {
        let frame = UiFrame {
            plan: Arc::new(UiDrawPlan {
                has_buttons: false,
                layers: vec![UiLayer {
                    safe_area: false,
                    canvas: "canvas".into(),
                    order: 0,
                    reference_height: 50.0,
                    rows: vec![UiRow {
                        owner_index: 1,
                        rect_id: String::new(),
                        layout_controlled: false,
                        parent: None,
                        rect: Some(UiRect::anchored(
                            [0.0, 0.0],
                            [0.0, 0.0],
                            [10.0, 5.0],
                            [70.0, 35.0],
                        )),
                        elements: vec![UiElement::Image {
                            id: "image".into(),
                            value: image,
                        }],
                        button: None,
                        scroll: None,
                        clip: None,
                        mirrored: false,
                    }],
                    mirror: false,
                }],
            }),
            overrides: Arc::default(),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
        };
        let screen = rect([0.0, 0.0], [200.0, 100.0]);
        let ctx = egui::Context::default();
        let mut painter = GameUiPainter::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let layer = ui.ctx().layer_painter(egui::LayerId::background());
                painter.paint(&layer, screen, &frame, textures);
            },
        );
        output.textures_delta.clear();
        output.shapes
    }

    fn meshes(shapes: &[egui::epaint::ClippedShape]) -> Vec<&egui::Mesh> {
        shapes
            .iter()
            .filter_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) => Some(&**mesh),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_simple_image_submits_one_textured_quad_as_before() {
        let textures = texture_map("frame", 32, 16);
        let image = UiImage {
            texture: Some("frame".into()),
            fill: 0.5,
            ..UiImage::default()
        };
        let shapes = paint_image(image.clone(), &textures);
        let meshes = meshes(&shapes);
        assert_eq!(meshes.len(), 1);
        // The rectangle is 10..70 by 5..35 units from the bottom left: 20..140
        // by 30..90 points; half of it fills from the left.
        let expected = egui::Shape::image(
            meshes[0].texture_id,
            rect([20.0, 30.0], [80.0, 90.0]),
            rect([0.0, 0.0], [0.5, 1.0]),
            Color32::WHITE,
        );
        assert_eq!(egui::Shape::Mesh(Arc::new(meshes[0].clone())), expected);
        // Borders on a Simple image change nothing.
        let bordered = paint_image(
            UiImage {
                border: [4.0; 4],
                ..image
            },
            &textures,
        );
        assert_eq!(
            shapes.iter().map(|s| &s.shape).collect::<Vec<_>>(),
            bordered.iter().map(|s| &s.shape).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_sliced_image_submits_nine_quads_with_corners_at_canvas_scale() {
        let textures = texture_map("frame", 32, 16);
        let sliced = UiImage {
            texture: Some("frame".into()),
            draw_as: UiImageDrawAs::Sliced,
            border: [8.0, 4.0, 2.0, 6.0],
            color: [1.0, 0.5, 0.25, 1.0],
            ..UiImage::default()
        };
        let shapes = paint_image(sliced.clone(), &textures);
        let meshes = meshes(&shapes);
        assert_eq!(meshes.len(), 1, "one mesh");
        let mesh = meshes[0];
        assert_eq!(mesh.vertices.len(), 36);
        // At two points a unit the left border is 16 points, the right 8, the
        // top 4 and the bottom 12, in a 120 by 60 rectangle at 20, 30.
        let corner = &mesh.vertices[0..4];
        let xs: Vec<f32> = corner.iter().map(|v| v.pos.x).collect();
        let ys: Vec<f32> = corner.iter().map(|v| v.pos.y).collect();
        assert_eq!((xs[0], ys[0]), (20.0, 30.0));
        assert!(xs.contains(&36.0) && ys.contains(&34.0), "{xs:?} {ys:?}");
        let uvs: Vec<_> = corner.iter().map(|v| (v.uv.x, v.uv.y)).collect();
        assert!(uvs.contains(&(0.25, 0.125)), "{uvs:?}");
        let last = &mesh.vertices[32..36];
        assert!(last.iter().any(|v| v.pos == pos2(140.0, 90.0)));
        assert!(last.iter().any(|v| v.pos == pos2(132.0, 78.0)));
        assert!(mesh.vertices.iter().all(|v| v.color == rgba(sliced.color)));
        // Sliced without a texture is a solid rectangle, as Simple is.
        let solid = paint_image(
            UiImage {
                texture: None,
                ..sliced
            },
            &textures,
        );
        assert!(matches!(&solid[0].shape, egui::Shape::Rect(shape)
            if shape.rect == rect([20.0, 30.0], [140.0, 90.0])));
    }

    #[test]
    fn a_check_mark_stays_inside_its_box_and_scales_with_it() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(28.0, 28.0));
        let [start, corner, end] = check_mark(rect);
        for point in [start, corner, end] {
            assert!(rect.shrink(2.0).contains(point), "{point:?}");
        }
        // Down to the corner, then up and to the right past where it began.
        assert!(corner.y > start.y && corner.x > start.x);
        assert!(end.y < start.y && end.x > corner.x);
        assert_eq!(check_width(rect), 4.0);
        let tiny = Rect::from_min_size(Pos2::ZERO, egui::vec2(3.0, 30.0));
        assert_eq!(check_width(tiny), 1.0, "never thinner than a pixel");
    }

    #[test]
    fn the_scroll_bar_sits_in_the_padding_when_there_is_room() {
        use rot_scene::game_ui::UiScroll;
        let group = Rect::from_min_size(pos2(100.0, 50.0), vec2(200.0, 120.0));
        let scroll = |horizontal, padding: f32, content| UiScroll {
            id: "list".into(),
            component: "list-layout".into(),
            horizontal,
            padding: [padding; 4],
            content,
            mirrored: false,
        };
        // A column padded by 10: a 100-high viewport over 300 of content.
        let column = scroll(false, 10.0, 300.0);
        let viewport = scroll_view(&column, group, 1.0, 0.0).0;
        let (bar, thick) = scroll_bar(&column, group, 1.0, 0.0).unwrap();
        assert_eq!(thick, 4.0);
        assert!(
            bar.left() >= viewport.right(),
            "clear of the items: {bar:?}"
        );
        assert!(bar.right() <= group.right(), "inside the group: {bar:?}");
        assert_eq!(
            (bar.left(), bar.right()),
            (293.0, 297.0),
            "centred in the padding"
        );
        assert_eq!(bar.top(), viewport.top(), "at the start");
        // A third of the content shows, so the thumb is a third of the track.
        assert!(
            (bar.height() - 100.0 / 3.0).abs() < 1e-3,
            "{}",
            bar.height()
        );
        let (end, _) = scroll_bar(&column, group, 1.0, 200.0).unwrap();
        assert!(
            (end.bottom() - viewport.bottom()).abs() < 1e-3,
            "at the end"
        );
        let (middle, _) = scroll_bar(&column, group, 1.0, 100.0).unwrap();
        assert!(middle.top() > bar.top() && middle.bottom() < end.bottom());

        // A row keeps it in the bottom padding.
        let row = scroll(true, 10.0, 500.0);
        let viewport = scroll_view(&row, group, 1.0, 0.0).0;
        let (bar, _) = scroll_bar(&row, group, 1.0, 0.0).unwrap();
        assert!(bar.top() >= viewport.bottom() && bar.bottom() <= group.bottom());
        assert_eq!(bar.left(), viewport.left());

        // Without padding it overlays the viewport's edge.
        let tight = scroll(false, 0.0, 300.0);
        let (bar, _) = scroll_bar(&tight, group, 1.0, 0.0).unwrap();
        assert_eq!((bar.left(), bar.right()), (296.0, 300.0));
        // Twice the scale, twice the size.
        let (big, thick) = scroll_bar(&column, group, 2.0, 0.0).unwrap();
        assert_eq!((thick, big.width()), (8.0, 8.0));
        // Everything fits: no bar.
        assert!(scroll_bar(&scroll(false, 10.0, 100.0), group, 1.0, 0.0).is_none());
    }

    #[test]
    fn a_placed_text_centres_its_rectangle_on_the_pixel() {
        let text = UiElement::Text {
            id: "label".into(),
            value: UiText::default(),
        };
        let mut overrides = std::collections::BTreeMap::new();
        let frame = |overrides: &std::collections::BTreeMap<_, _>| UiFrame {
            plan: Arc::new(UiDrawPlan {
                has_buttons: false,
                layers: Vec::new(),
            }),
            overrides: Arc::new(overrides.clone()),
            strings: Arc::default(),
            language: Arc::default(),
            prompts: Arc::default(),
            direction: Default::default(),
        };
        // The Game content starts at 100, 50 in points; two pixels a point.
        let screen = rect([100.0, 50.0], [740.0, 410.0]);
        let authored = rect([10.0, 10.0], [90.0, 30.0]);
        let elements = [text];
        let unplaced = placed_rect(&frame(&overrides), &elements, screen, authored, 2.0);
        assert_eq!(unplaced, authored);
        overrides.insert(
            "label".to_owned(),
            rot_scene::game_ui::UiOverride {
                position: Some([300.0, 120.0]),
                ..Default::default()
            },
        );
        let placed = placed_rect(&frame(&overrides), &elements, screen, authored, 2.0);
        assert_eq!(placed.center(), pos2(250.0, 110.0));
        assert_eq!(placed.size(), authored.size());
    }
}

#[cfg(test)]
#[path = "game_ui_opacity_tests.rs"]
mod opacity_tests;

#[cfg(test)]
#[path = "game_ui_pixel_size_tests.rs"]
mod pixel_size_tests;
