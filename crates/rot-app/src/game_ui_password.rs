//! Password masks and the gaps they share with the actual text.
use crate::egui;
use unicode_segmentation::UnicodeSegmentation;

/// Byte offsets of the gaps between whole characters, including both ends.
pub(crate) struct Dots(Vec<usize>);

impl Dots {
    pub(crate) fn new(text: &str) -> Self {
        Self(
            text.grapheme_indices(true)
                .map(|(at, _)| at)
                .chain(std::iter::once(text.len()))
                .collect(),
        )
    }

    fn count(&self) -> usize {
        self.0.len() - 1
    }

    pub(crate) fn shown(&self, dot: char) -> String {
        std::iter::repeat_n(dot, self.count()).collect()
    }

    pub(crate) fn shown_byte(&self, at: usize, dot: char) -> usize {
        self.0.partition_point(|gap| *gap < at).min(self.count()) * dot.len_utf8()
    }

    pub(crate) fn text_byte(&self, at: usize, dot: char) -> usize {
        self.0[(at / dot.len_utf8()).min(self.count())]
    }
}

/// Use the chosen font when it has a bullet, or a font with a visible dot.
pub(crate) fn font_and_dot(ctx: &egui::Context, font: egui::FontId) -> (egui::FontId, char) {
    ctx.fonts_mut(|fonts| {
        let fallback = egui::FontId::proportional(font.size);
        if fonts.has_glyphs(&font, "•") {
            (font, '•')
        } else if fonts.has_glyphs(&fallback, "•") {
            (fallback, '•')
        } else if fonts.has_glyphs(&font, ".") {
            (font, '.')
        } else {
            (fallback, '.')
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn password_uses_a_font_with_a_dot_when_the_chosen_font_lacks_one() {
        let ctx = egui::Context::default();
        let mut definitions = egui::FontDefinitions::default();
        definitions.font_data.insert(
            "hebrew-only".into(),
            Arc::new(egui::FontData::from_static(include_bytes!(
                "../test-data/NotoSansHebrew-Subset.ttf"
            ))),
        );
        let family = egui::FontFamily::Name("hebrew-only".into());
        definitions
            .families
            .insert(family.clone(), vec!["hebrew-only".into()]);
        ctx.set_fonts(definitions);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = egui::FontId::new(20.0, family.clone());
            assert!(!ctx.fonts_mut(|fonts| fonts.has_glyphs(&font, "•")));
            let (chosen, dot) = font_and_dot(ui.ctx(), font);
            assert_eq!(chosen.family, egui::FontFamily::Proportional);
            assert!(ctx.fonts_mut(|fonts| fonts.has_glyphs(&chosen, &dot.to_string())));
        });
        output.textures_delta.clear();
    }
}
