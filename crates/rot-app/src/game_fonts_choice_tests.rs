//! A Font per Text: each listed font's own family, the fallback order, and
//! a Font not in the list. The two fonts are egui's built-in proportional
//! and monospace fonts, read from the binary; no font file is committed.
use super::*;
use egui::{FontId, RawInput};

fn pass(ctx: &egui::Context, mut run: impl FnMut(&egui::Context)) {
    let mut output = ctx.run_ui(RawInput::default(), |ui| run(ui.ctx()));
    output.textures_delta.clear();
}

/// egui's first proportional and first monospace font, as Game Fonts
/// listed at `Assets/Fonts/Sans.ttf` and `Assets/Fonts/Mono.ttf`.
fn two_fonts() -> LoadedFonts {
    let definitions = FontDefinitions::default();
    let bytes = |family: &egui::FontFamily| {
        let name = &definitions.families[family][0];
        definitions.font_data[name].bytes().to_vec()
    };
    let sans = bytes(&egui::FontFamily::Proportional);
    let mono = bytes(&egui::FontFamily::Monospace);
    let loaded = load(
        &[
            "Assets/Fonts/Sans.ttf".into(),
            "Assets/Fonts/Mono.ttf".into(),
        ],
        |path, _| {
            Ok(if path.ends_with("Sans.ttf") {
                sans.clone()
            } else {
                mono.clone()
            })
        },
    );
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    loaded
}

#[test]
fn each_font_draws_first_and_falls_back_down_the_list_then_to_the_built_in_font() {
    let ctx = egui::Context::default();
    let fonts = two_fonts().fonts;
    let mut chosen = Vec::new();
    for _ in 0..2 {
        pass(&ctx, |ctx| {
            chosen = [
                "",
                "Assets/Fonts/Sans.ttf",
                "Assets/Fonts/Mono.ttf",
                "Assets/Fonts/Gone.ttf",
            ]
            .map(|path| fonts.family_for(ctx, path))
            .to_vec();
        });
    }
    let own = |index: usize| egui::FontFamily::Name(format!("{FONT_PREFIX}{index}").into());
    assert_eq!(
        chosen,
        [
            Some(egui::FontFamily::Name(FAMILY.into())),
            Some(own(0)),
            Some(own(1)),
            None,
        ]
    );
    // The order a character is looked for in: the chosen font, the rest of
    // the list, then the built-in fonts.
    ctx.fonts(|installed| {
        let families = &installed.definitions().families;
        let names = |family: &egui::FontFamily| families[family].clone();
        let default = names(&egui::FontFamily::Name(FAMILY.into()));
        let mono = names(&own(1));
        assert_eq!(default[0], "rot-game-font:0:Assets/Fonts/Sans.ttf");
        assert_eq!(default[1], "rot-game-font:1:Assets/Fonts/Mono.ttf");
        assert_eq!(mono[0], default[1]);
        assert_eq!(mono[1], default[0]);
        assert_eq!(mono[2..], default[2..], "then the built-in fonts");
        assert!(mono.len() > 2);
    });
    // Drawn: the monospace choice lays out "iii" as wide as "WWW"; the
    // default (proportional first) does not.
    let width = |family: &egui::FontFamily, text: &str| {
        ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(
                    text.into(),
                    FontId::new(20.0, family.clone()),
                    Default::default(),
                )
                .size()
                .x
        })
    };
    let mono = own(1);
    assert_eq!(width(&mono, "iii"), width(&mono, "WWW"));
    let sans = own(0);
    assert!(width(&sans, "iii") < width(&sans, "WWW"));
}

/// Paint Texts whose Fonts are `fonts` twice with the two-font list and
/// return the families their glyphs were laid out in, and the painter.
fn paint_texts(fonts: &[&str]) -> (Vec<egui::FontFamily>, crate::game_ui::GameUiPainter) {
    use rot_scene::game_ui::{UiDrawPlan, UiElement, UiFrame, UiLayer, UiRect, UiRow, UiText};
    let rows = fonts
        .iter()
        .enumerate()
        .map(|(index, font)| UiRow {
            owner_index: index,
            rect_id: String::new(),
            layout_controlled: false,
            parent: None,
            rect: Some(UiRect::default()),
            elements: vec![UiElement::Text {
                id: format!("text-{index}"),
                value: UiText {
                    font: (*font).into(),
                    ..UiText::default()
                },
            }],
            button: None,
            scroll: None,
            clip: None,
            mirrored: false,
        })
        .collect();
    let frame = UiFrame {
        plan: std::sync::Arc::new(UiDrawPlan {
            layers: vec![UiLayer {
                safe_area: false,
                canvas: "canvas".into(),
                order: 0,
                reference_height: 200.0,
                rows,
                mirror: false,
            }],
            has_buttons: false,
        }),
        overrides: Default::default(),
        strings: Default::default(),
        language: Default::default(),
        prompts: Arc::default(),
        direction: Default::default(),
    };
    let ctx = egui::Context::default();
    let mut painter = crate::game_ui::GameUiPainter::default();
    painter.set_fonts(two_fonts().fonts);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
    let mut families = Vec::new();
    for _ in 0..2 {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            },
            |ui| {
                let layer = ui.ctx().layer_painter(egui::LayerId::background());
                painter.paint(&layer, screen, &frame, &Default::default());
            },
        );
        output.textures_delta.clear();
        families = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => {
                    Some(text.galley.job.sections[0].format.font_id.family.clone())
                }
                _ => None,
            })
            .collect();
    }
    (families, painter)
}

#[test]
fn a_text_draws_with_its_font_and_one_not_in_the_list_warns_once() {
    let (families, painter) = paint_texts(&["", "Assets/Fonts/Mono.ttf", "Assets/Fonts/Gone.ttf"]);
    assert_eq!(
        families,
        [
            egui::FontFamily::Name(FAMILY.into()),
            egui::FontFamily::Name(format!("{FONT_PREFIX}1").into()),
            egui::FontFamily::Name(FAMILY.into()),
        ]
    );
    // Painted twice; warned once, naming the Text and the path.
    assert_eq!(
        painter.missing_fonts(),
        [("text-2".to_owned(), "Assets/Fonts/Gone.ttf".to_owned())]
    );
}

#[test]
fn a_list_without_the_font_gives_none_and_an_empty_list_the_proportional_family() {
    let ctx = egui::Context::default();
    let empty = GameFonts::default();
    let mut chosen = Vec::new();
    pass(&ctx, |ctx| {
        chosen = vec![
            empty.family_for(ctx, ""),
            empty.family_for(ctx, "Assets/Fonts/Sans.ttf"),
        ];
    });
    assert_eq!(chosen, [Some(egui::FontFamily::Proportional), None]);
}
