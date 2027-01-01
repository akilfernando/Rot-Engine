//! What a mixed text is drawn as: which letter is where, in which form.
//! The fonts are cut down from Noto Sans Arabic and Noto Sans Hebrew
//! (`test-data`); other letters come from egui's own.
use super::*;
use egui::text::TextFormat;
use egui::{FontFamily, FontId};

const ARABIC: &[u8] = include_bytes!("../../test-data/NotoSansArabic-Subset.ttf");
const HEBREW: &[u8] = include_bytes!("../../test-data/NotoSansHebrew-Subset.ttf");
const SIZE: f32 = 32.0;

pub(crate) fn context() -> egui::Context {
    let ctx = egui::Context::default();
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in [("hebrew", HEBREW), ("arabic", ARABIC)] {
        (fonts.font_data).insert(name.into(), Arc::new(egui::FontData::from_static(bytes)));
        for family in fonts.families.values_mut() {
            family.insert(0, name.into());
        }
    }
    ctx.set_fonts(fonts);
    pass(&ctx, |_| ());
    ctx
}

fn pass<R>(ctx: &egui::Context, run: impl FnOnce(&egui::Context) -> R) -> R {
    let mut run = Some(run);
    let mut result = None;
    let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
        if let Some(run) = run.take() {
            result = Some(run(ui.ctx()));
        }
    });
    output.textures_delta.clear();
    result.unwrap()
}

fn job(text: &str, width: f32) -> LayoutJob {
    LayoutJob::simple(
        text.into(),
        FontId::new(SIZE, FontFamily::Proportional),
        Color32::PLACEHOLDER,
        width,
    )
}

fn laid(ctx: &egui::Context, text: &str, width: f32) -> LaidText {
    pass(ctx, |ctx| {
        lay_out(ctx, job(text, width), TextDirection::Automatic)
    })
}

/// The characters of each line from left to right, as they are seen.
fn seen(text: &LaidText) -> Vec<String> {
    let map = text.map.as_ref().expect("the text is reordered");
    let source = text.galley.text();
    map.rows
        .iter()
        .map(|row| {
            assert!(
                row.cells
                    .windows(2)
                    .all(|pair| pair[0].2[1] <= pair[1].2[0] + 0.001),
                "characters lie side by side: {row:?}"
            );
            row.cells
                .iter()
                .map(|(bytes, ..)| &source[bytes.clone()])
                .collect()
        })
        .collect()
}

/// What is drawn: the corner in the font picture and the place of every
/// visible glyph of a row, from left to right.
fn shapes(text: &LaidText, row: usize) -> Vec<([u16; 2], f32)> {
    let mut found: Vec<_> = text.galley.rows[row]
        .glyphs
        .iter()
        .filter(|glyph| !glyph.uv_rect.is_nothing())
        .map(|glyph| (glyph.uv_rect.min, glyph.pos.x))
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found
}

fn forms(text: &LaidText) -> Vec<[u16; 2]> {
    let mut forms: Vec<_> = shapes(text, 0).into_iter().map(|(uv, _)| uv).collect();
    forms.sort();
    forms
}

#[test]
fn an_arabic_word_is_drawn_as_egui_joins_it() {
    let ctx = context();
    for word in ["سلام", "مرحبا", "لا", "الله", "بِسْمِ", "نقطة"] {
        let laid = laid(&ctx, word, f32::INFINITY);
        let whole = pass(&ctx, |ctx| {
            ctx.fonts_mut(|fonts| fonts.layout_job(job(word, f32::INFINITY)))
        });
        let whole = LaidText {
            galley: whole,
            map: None,
        };
        assert_eq!(shapes(&laid, 0), shapes(&whole, 0), "{word}");
        assert!(
            (laid.galley.size().x - whole.galley.size().x).abs() <= 1.0,
            "{word}"
        );
        let last_first: String = {
            use unicode_segmentation::UnicodeSegmentation;
            word.graphemes(true).rev().collect()
        };
        assert_eq!(seen(&laid), [last_first]);
    }
}

#[test]
fn mixed_lines_show_every_run_in_its_place() {
    let ctx = context();
    for (text, shown) in [
        // A Hebrew line: the words and the letters run from the right.
        ("שלום עולם", "םלוע םולש"),
        // An Arabic greeting with a Latin name and a number, which belongs
        // to the name before it.
        ("مرحبا Ali 25!", "!Ali 25 ابحرم"),
        // The same in a line that starts in Latin letters.
        ("Hi مرحبا 25", "Hi 25 ابحرم"),
        // A number after Arabic letters is part of the Arabic.
        ("Ali مرحبا 25!", "Ali 25 ابحرم!"),
        // Brackets keep facing what they hold: the characters are seen in
        // this order, each drawn as its mirror image.
        ("(سلام)", ")مالس("),
        // Arabic digits read from left to right.
        ("في ١٢٣", "١٢٣ يف"),
        // A percent sign follows the number: to its left after Arabic
        // letters, to its right after Hebrew ones, as Unicode says; and a
        // number a string format wrote is kept whole.
        ("مستوى 12.5%", "%12.5 ىوتسم"),
        ("רמה 12.5%", "12.5% המר"),
        (
            "مستوى \u{2066}-12.5%\u{2069}",
            "\u{2069}-12.5%\u{2066} ىوتسم",
        ),
    ] {
        assert_eq!(seen(&laid(&ctx, text, f32::INFINITY)), [shown], "{text}");
    }
}

#[test]
fn a_bracket_in_a_right_to_left_line_is_turned_round() {
    let ctx = context();
    let mixed = laid(&ctx, "(سلام)", f32::INFINITY);
    let drawn = |glyph: usize| {
        let row = &mixed.galley.rows[0];
        let visible: Vec<_> = row
            .glyphs
            .iter()
            .filter(|glyph| !glyph.uv_rect.is_nothing())
            .collect();
        if glyph == 0 {
            visible[0].chr
        } else {
            visible[visible.len() - 1].chr
        }
    };
    assert_eq!(
        (drawn(0), drawn(1)),
        ('(', ')'),
        "from left to right they still open and close"
    );
}

#[test]
fn a_wrapped_paragraph_breaks_in_reading_order() {
    let ctx = context();
    let text = "مرحبا Ali هذا سلام";
    let first = laid(&ctx, "مرحبا Ali هذا", f32::INFINITY).galley.size().x;
    let wrapped = laid(&ctx, text, first + 4.0);
    assert_eq!(seen(&wrapped), ["اذه Ali ابحرم", "مالس"]);
    // Both lines start at the right.
    let job = LayoutJob {
        halign: Align::Max,
        ..job(text, first + 4.0)
    };
    let right = pass(&ctx, |ctx| lay_out(ctx, job, TextDirection::Automatic));
    for row in &right.galley.rows {
        assert!((row.pos.x + row.row.size.x).abs() <= 1.0, "{:?}", row.pos);
    }
    // One that starts on a new line is a paragraph with its own direction.
    let two = laid(&ctx, "سلام Ali\nAli سلام", f32::INFINITY);
    assert_eq!(seen(&two), ["Ali مالس", "Ali مالس"]);
    let map = two.map.as_ref().unwrap();
    assert!(map.rows[0].right_to_left && !map.rows[1].right_to_left);
    assert!(two.galley.rows[0].ends_with_newline);
}

#[test]
fn letters_stay_joined_across_a_colour_a_slant_and_a_size() {
    let ctx = context();
    let word = "سلام";
    let split = "سل".len();
    let styled = |second: TextFormat| {
        let mut job = LayoutJob::default();
        let first = TextFormat {
            font_id: FontId::new(SIZE, FontFamily::Proportional),
            color: Color32::RED,
            ..Default::default()
        };
        job.append(&word[..split], 0.0, first);
        job.append(&word[split..], 0.0, second);
        pass(&ctx, |ctx| lay_out(ctx, job, TextDirection::Automatic))
    };
    let plain = laid(&ctx, word, f32::INFINITY);
    let format = |size, italics| TextFormat {
        font_id: FontId::new(size, FontFamily::Proportional),
        color: Color32::BLUE,
        italics,
        ..Default::default()
    };
    for italics in [false, true] {
        let mixed = styled(format(SIZE, italics));
        assert_eq!(
            shapes(&mixed, 0),
            shapes(&plain, 0),
            "the same glyphs in the same places"
        );
        // The letters read first are at the right.
        let row = &mixed.galley.rows[0].row;
        let color = |glyph: &egui::epaint::text::Glyph| {
            row.visuals.mesh.vertices[glyph.first_vertex as usize].color
        };
        let shown: Vec<_> = row
            .glyphs
            .iter()
            .filter(|glyph| !glyph.uv_rect.is_nothing())
            .map(color)
            .collect();
        assert_eq!(shown.first(), Some(&Color32::BLUE));
        assert_eq!(shown.last(), Some(&Color32::RED));
    }
    // Twice as large from the middle of the word: still in joined forms.
    let larger = styled(format(SIZE * 2.0, false));
    let large = {
        let mut job = LayoutJob::default();
        job.append(word, 0.0, format(SIZE * 2.0, false));
        pass(&ctx, |ctx| lay_out(ctx, job, TextDirection::Automatic))
    };
    for form in forms(&larger) {
        assert!(
            forms(&large).contains(&form) || forms(&plain).contains(&form),
            "a letter fell out of its word"
        );
    }
}

#[test]
fn marks_sit_on_their_letters() {
    let ctx = context();
    for (text, letters) in [("שָׁלוֹם", 4), ("بِسْمِ", 3)] {
        let laid = laid(&ctx, text, f32::INFINITY);
        let row = &laid.map.as_ref().unwrap().rows[0];
        assert_eq!(
            row.cells.len(),
            letters,
            "a letter and its marks are one character"
        );
        for glyph in &laid.galley.rows[0].glyphs {
            if glyph.uv_rect.is_nothing() {
                continue;
            }
            let middle = glyph.pos.x + glyph.uv_rect.offset.x + glyph.uv_rect.size.x * 0.5;
            let held = row
                .cells
                .iter()
                .any(|(_, _, x)| middle >= x[0] - SIZE * 0.2 && middle <= x[1] + SIZE * 0.2);
            assert!(held, "{text}: {middle}");
        }
    }
}

#[test]
fn a_cut_line_ends_with_its_dots_on_the_side_it_ends_on() {
    let ctx = context();
    let cut = |text: &str| {
        let mut job = job(text, 110.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        pass(&ctx, |ctx| lay_out(ctx, job, TextDirection::Automatic))
    };
    let arabic = cut("مرحبا سلام مرحبا");
    assert!(arabic.galley.elided);
    let glyphs = &arabic.galley.rows[0].glyphs;
    assert_eq!(glyphs.first().unwrap().chr, '…');
    assert!(
        seen(&arabic)[0].ends_with("ابحرم"),
        "the start is kept: {:?}",
        seen(&arabic)
    );
    assert!(arabic.galley.size().x <= 111.0);
    let latin = cut("Hello سلام مرحبا");
    assert_eq!(latin.galley.rows[0].glyphs.last().unwrap().chr, '…');
}

#[test]
fn wrapping_field_spaces_hang_away_from_the_start_of_the_row() {
    let ctx = context();
    for (word, right_to_left) in [("שלום", true), ("مرحبا", true), ("WIDE", false)] {
        let align_right = !right_to_left;
        let word_width = pass(&ctx, |ctx| {
            lay_out_field(ctx, job(word, 500.0), align_right)
        })
        .galley
        .rows[0]
            .row
            .size
            .x;
        let width = word_width.ceil() + 1.0;
        let prefix = format!("{word}   ");
        let text = format!("{prefix}{word}");
        let laid = pass(&ctx, |ctx| {
            lay_out_field(ctx, job(&text, width), align_right)
        });
        let row = &laid.map.as_ref().unwrap().rows[0];
        let placed = &laid.galley.rows[0];
        assert!(laid.galley.rows.len() > 1, "{text}");
        assert_eq!(row.bytes, 0..prefix.len());
        assert_eq!(row.right_to_left, right_to_left);
        assert!(
            placed.row.size.x > width,
            "the spaces must overhang: {text}"
        );
        let (_, _, first) = row
            .cells
            .iter()
            .find(|(bytes, _, _)| bytes.start == 0)
            .unwrap();
        if right_to_left {
            assert!(
                (first[1] - width).abs() < 0.01,
                "{text}: {first:?}, width {width}"
            );
            assert!((placed.rect().right() - width).abs() < 0.01);
            assert!(placed.pos.x < 0.0, "the spaces hang off the left edge");
        } else {
            assert_eq!(first[0], 0.0, "the row starts at the left edge");
            assert_eq!(placed.pos.x, 0.0);
        }
    }
}

#[test]
fn a_press_finds_the_gap_where_the_caret_is_drawn() {
    let ctx = context();
    for text in ["مرحبا Ali 25", "Ali שלום 25 x", "שָׁלוֹם"] {
        let laid = laid(&ctx, text, f32::INFINITY);
        let row = &laid.map.as_ref().unwrap().rows[0];
        for (bytes, right_to_left, x) in &row.cells {
            for (point, side) in [(x[0] + 0.1, 0), (x[1] - 0.1, 1)] {
                let caret = laid.caret_at(egui::vec2(point, 5.0));
                assert!(
                    (laid.caret_x(caret) - x[side]).abs() < 0.01,
                    "{text} {bytes:?}"
                );
                let start = (side == 1) == *right_to_left;
                assert_eq!(caret.at, if start { bytes.start } else { bytes.end });
            }
        }
        // All of it is one box; a range over a change of direction is more.
        assert_eq!(laid.selected(0..text.len()).len(), 1);
    }
    let mixed = laid(&ctx, "ab שלום", f32::INFINITY);
    assert_eq!(mixed.selected(1.."ab של".len()).len(), 2);
}

#[test]
fn text_without_right_to_left_letters_is_egui_s_own() {
    let ctx = context();
    pass(&ctx, |ctx| {
        for text in ["Play", "Émigré 25%", "日本語", ""] {
            let own = ctx.fonts_mut(|fonts| fonts.layout_job(job(text, 200.0)));
            for direction in [TextDirection::Automatic, TextDirection::RightToLeft] {
                let laid = lay_out(ctx, job(text, 200.0), direction);
                assert!(Arc::ptr_eq(&laid.galley, &own), "{text}: the same galley");
                assert!(!laid.is_reordered());
            }
        }
        let cached = ctx.data(|data| {
            data.get_temp::<Arc<Mutex<Cache>>>(egui::Id::unique("rot-bidi-text"))
                .is_some()
        });
        assert!(!cached, "nothing was made for it");
    });
}

#[test]
fn a_text_is_laid_out_once_while_it_is_shown() {
    let ctx = context();
    let first = laid(&ctx, "سلام", 200.0);
    let again = laid(&ctx, "سلام", 200.0);
    assert!(Arc::ptr_eq(&first.galley, &again.galley));
    // Not shown for a pass: forgotten.
    pass(&ctx, |_| ());
    laid(&ctx, "شكرا", 200.0);
    laid(&ctx, "شكرا", 200.0);
    let cache = ctx.data(|data| {
        data.get_temp::<Arc<Mutex<Cache>>>(egui::Id::unique("rot-bidi-text"))
            .unwrap()
    });
    assert_eq!(cache.lock().unwrap().texts.len(), 1);
}

/// The cost of 1,000 short texts, by egui alone and through [`lay_out`].
/// Run by hand: `-- --ignored --nocapture a_thousand_short_texts_cost`.
#[test]
#[ignore = "prints timings; run by hand on a quiet machine"]
fn a_thousand_short_texts_cost() {
    use std::time::{Duration, Instant};
    const ROUNDS: usize = 15;
    // No two texts share a word, as one would then be laid out for both.
    let texts = |letters: &str| -> Vec<String> {
        let letters: Vec<char> = letters.chars().collect();
        let word = |mut number: usize| -> String {
            (0..5)
                .map(|_| {
                    let letter = letters[number % letters.len()];
                    number = number / letters.len() + 3;
                    letter
                })
                .collect()
        };
        (0..1000)
            .map(|index| format!("{} {} {index}", word(index * 2), word(index * 2 + 1)))
            .collect()
    };
    let latin = texts("abcdefgh");
    let arabic = texts("سلامبرحن");
    let runs = [
        ("Latin, egui alone", &latin, false),
        ("Latin, lay_out", &latin, true),
        ("Arabic, egui alone", &arabic, false),
        ("Arabic, lay_out", &arabic, true),
    ];
    let mut times: [[Vec<Duration>; 2]; 4] = Default::default();
    // The four take turns, so the machine's load falls on them alike.
    for _ in 0..ROUNDS {
        for ((_, texts, ours), times) in runs.iter().zip(&mut times) {
            let ctx = context();
            let run = || {
                pass(&ctx, |ctx| {
                    let start = Instant::now();
                    for text in *texts {
                        let job = job(text, f32::INFINITY);
                        if *ours {
                            lay_out(ctx, job, TextDirection::Automatic);
                        } else {
                            ctx.fonts_mut(|fonts| fonts.layout_job(job));
                        }
                    }
                    start.elapsed()
                })
            };
            // The letters themselves are drawn into the font picture once.
            run();
            pass(&ctx, |_| ());
            pass(&ctx, |_| ());
            times[0].push(run());
            times[1].push(run());
        }
    }
    for ((name, ..), [new, again]) in runs.iter().zip(times) {
        let middle = |mut times: Vec<Duration>| {
            times.sort_unstable();
            times[ROUNDS / 2]
        };
        println!(
            "{name}: new {:?}, shown again {:?}",
            middle(new),
            middle(again)
        );
    }
}
