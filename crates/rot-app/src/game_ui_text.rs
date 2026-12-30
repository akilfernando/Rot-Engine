//! How a Canvas Text is laid out: one style, or the runs of a Rich Text,
//! and the measuring that sizes a fitted Text's rectangle. Painting and
//! measuring build the same job, so a fitted box holds the text it draws.
use crate::game_ui::{multiply_color, rgba};
use eframe::egui;
use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{Align, Color32, FontFamily, FontId};
use rot_scene::game_ui::rich::UiRun;
use rot_scene::game_ui::{UiAlignX, UiText};
use rot_scene::localization::direction::TextDirection;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

/// The faces a Text draws with. Bold and italic runs without their own face
/// use the regular one; italic ones are then slanted.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Faces {
    pub regular: FontFamily,
    pub bold: Option<FontFamily>,
    pub italic: Option<FontFamily>,
}

/// Where a Text's lines go. Start is the side the shown language starts on.
pub(crate) fn halign(style: &UiText, right_to_left: bool) -> Align {
    match style.align_x {
        UiAlignX::Start if right_to_left => Align::Max,
        UiAlignX::Start => Align::Min,
        UiAlignX::Left => Align::Min,
        UiAlignX::Center => Align::Center,
        UiAlignX::Right => Align::Max,
    }
}

/// The job for a Text at `scale` points a reference unit, wrapping at
/// `width` points. Without runs it is one section in the placeholder colour,
/// as a Text has always been drawn; with runs, each has its own face, size
/// and colour, times `tint`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn layout_job(
    right_to_left: bool,
    style: &UiText,
    text: &str,
    runs: Option<&[UiRun]>,
    faces: &Faces,
    scale: f32,
    width: f32,
    color: [f32; 4],
    tint: [f32; 4],
) -> LayoutJob {
    let Some(runs) = runs else {
        let font = FontId::new(style.font_size * scale, faces.regular.clone());
        let mut job = LayoutJob::simple(text.to_owned(), font, Color32::PLACEHOLDER, width);
        job.halign = halign(style, right_to_left);
        return job;
    };
    let mut job = LayoutJob {
        wrap: TextWrapping {
            max_width: width,
            ..Default::default()
        },
        break_on_newline: true,
        halign: halign(style, right_to_left),
        ..Default::default()
    };
    for run in runs {
        let (family, slant) = match (&faces.bold, &faces.italic) {
            (_, Some(italic)) if run.italic => (italic, false),
            (Some(bold), _) if run.bold => (bold, run.italic),
            _ => (&faces.regular, run.italic),
        };
        let size = (style.font_size * run.size).clamp(1.0, 1024.0) * scale;
        job.append(
            &run.text,
            0.0,
            TextFormat {
                font_id: FontId::new(size, family.clone()),
                color: rgba(multiply_color(run.color.unwrap_or(color), tint)),
                italics: slant,
                ..Default::default()
            },
        );
    }
    job
}

/// Measured Texts, by component ID, each with what it was measured from,
/// and the last plan placed by them.
#[derive(Default)]
pub(crate) struct FitCache {
    /// By Text: what it was measured from, its size, and the pass that last
    /// used it.
    sizes: HashMap<String, (u64, [f32; 2], u64)>,
    pass: u64,
    /// How many Texts have been laid out to be measured.
    pub measured: u64,
    last: Option<(
        Weak<rot_scene::game_ui::UiDrawPlan>,
        rot_scene::game_ui::fit::UiFitted,
        Arc<rot_scene::game_ui::UiDrawPlan>,
    )>,
}

/// What a measurement depends on: the shown text, its tags, size, faces,
/// wrap width and the Canvas scale. A language change shows as the text.
fn measure_key(
    request: &rot_scene::game_ui::fit::UiMeasure<'_>,
    faces: &Faces,
    direction: TextDirection,
) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    request.text.hash(&mut hasher);
    request.rich.hash(&mut hasher);
    request.style.font_size.to_bits().hash(&mut hasher);
    request.wrap.map(f32::to_bits).hash(&mut hasher);
    request.scale.to_bits().hash(&mut hasher);
    direction.hash(&mut hasher);
    for face in [
        Some(&faces.regular),
        faces.bold.as_ref(),
        faces.italic.as_ref(),
    ] {
        face.map(|face| format!("{face:?}")).hash(&mut hasher);
    }
    hasher.finish()
}

impl FitCache {
    /// Before a pass over `plan`. A new plan keeps the sizes the last pass
    /// used, so an edit that rebuilds the plan measures only what changed,
    /// and forgets the rest.
    pub(crate) fn begin(&mut self, plan: &Arc<rot_scene::game_ui::UiDrawPlan>) {
        self.pass += 1;
        if self
            .last
            .as_ref()
            .is_some_and(|(source, ..)| source.as_ptr() != Arc::as_ptr(plan))
        {
            let previous = self.pass - 1;
            self.sizes.retain(|_, (.., used)| *used >= previous);
        }
    }

    /// A fitted Text's size in reference units: the last one when nothing
    /// it depends on changed, else laid out now with `job`.
    pub(crate) fn size(
        &mut self,
        ctx: &egui::Context,
        request: &rot_scene::game_ui::fit::UiMeasure<'_>,
        faces: &Faces,
        direction: TextDirection,
        job: impl FnOnce() -> LayoutJob,
    ) -> [f32; 2] {
        let key = measure_key(request, faces, direction);
        if let Some((known, size, used)) = self.sizes.get_mut(request.id) {
            if *known == key {
                *used = self.pass;
                return *size;
            }
        }
        self.measured += 1;
        let galley = crate::bidi_text::lay_out(ctx, job(), direction).galley;
        let scale = request.scale.max(f32::MIN_POSITIVE);
        let size = [galley.size().x / scale, galley.size().y / scale];
        self.sizes
            .insert(request.id.to_owned(), (key, size, self.pass));
        size
    }

    /// The plan placed as `fitted` says: the last one when the result is the
    /// same for the same plan, so an unchanged frame keeps its plan.
    pub(crate) fn plan(
        &mut self,
        plan: &Arc<rot_scene::game_ui::UiDrawPlan>,
        fitted: &rot_scene::game_ui::fit::UiFitted,
    ) -> Arc<rot_scene::game_ui::UiDrawPlan> {
        if let Some((source, last, placed)) = &self.last {
            if source.as_ptr() == Arc::as_ptr(plan) && last == fitted {
                return Arc::clone(placed);
            }
        }
        let placed = Arc::new(plan.fitted(fitted));
        self.last = Some((Arc::downgrade(plan), fitted.clone(), Arc::clone(&placed)));
        placed
    }
}

#[cfg(test)]
#[path = "game_ui_text_tests.rs"]
mod tests;
