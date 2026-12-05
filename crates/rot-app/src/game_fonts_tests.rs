//! Game fonts: untrusted font files, the ordered list, and non-Latin text
//! with a font found on this machine at run time. No font is committed.
use super::*;
use egui::{FontId, RawInput};
use std::collections::BTreeMap;

const TABLE: usize = 64;

/// A table directory with the given tables, each 64 bytes of filler, at
/// `base` in a file. A `head` table has a design grid of `units` per em.
fn header_at(base: usize, version: &[u8; 4], tags: &[&[u8; 4]], units: u16) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(version);
    bytes.extend_from_slice(&(tags.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&[0; 6]);
    let data = base + 12 + tags.len() * 16;
    for (index, tag) in tags.iter().enumerate() {
        bytes.extend_from_slice(*tag);
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&((data + index * TABLE) as u32).to_be_bytes());
        bytes.extend_from_slice(&(TABLE as u32).to_be_bytes());
    }
    for tag in tags {
        let mut table = vec![0x5a; TABLE];
        if *tag == b"head" {
            table[18..20].copy_from_slice(&units.to_be_bytes());
        }
        bytes.extend(table);
    }
    bytes
}

fn header(version: &[u8; 4], tags: &[&[u8; 4]]) -> Vec<u8> {
    header_at(0, version, tags, 1000)
}

#[test]
fn a_bad_font_is_refused_by_reason() {
    for (bytes, reason) in [
        (Vec::new(), "not a TrueType or OpenType font"),
        (b"hello, world".to_vec(), "not a TrueType or OpenType font"),
        (b"ttcf\0\x01\0\0\0\0\0\0".to_vec(), "no fonts"),
        (
            b"ttcf\0\x01\0\0\0\0\0\x01\xff\xff\xff\xff".to_vec(),
            "not a TrueType",
        ),
        (b"\0\x01\0\0\0\x09\0\0\0\0\0\0".to_vec(), "damaged"),
        (header(b"OTTO", &[b"head", b"glyf"]), "no character map"),
        (header(b"wOFF", &[b"cmap"]), "not a TrueType"),
        (header(b"\0\x01\0\0", &[b"cmap"]), "header is damaged"),
        (
            header_at(0, b"\0\x01\0\0", &[b"cmap", b"head"], 0),
            "header is damaged",
        ),
    ] {
        let error = check_font(&bytes).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    assert_eq!(
        check_font(&header(b"\0\x01\0\0", &[b"cmap", b"head"])),
        Ok(())
    );
    assert_eq!(check_font(&header(b"true", &[b"head", b"cmap"])), Ok(()));
    let mut collection = b"ttcf\0\x01\0\0\0\0\0\x01\0\0\0\x10".to_vec();
    collection.extend(header_at(16, b"OTTO", &[b"cmap", b"head"], 2048));
    assert_eq!(check_font(&collection), Ok(()));
}

fn files(entries: &[(&str, Vec<u8>)]) -> BTreeMap<String, Vec<u8>> {
    entries
        .iter()
        .map(|(path, bytes)| ((*path).to_owned(), bytes.clone()))
        .collect()
}

/// Load with a stand-in for the font checks: a file reading `font` is one.
fn load_fakes(
    paths: &[String],
    read: impl FnMut(&str, usize) -> Result<Vec<u8>, String>,
) -> LoadedFonts {
    load_checked(paths, read, |data| {
        if data.bytes() == b"font" {
            Ok(())
        } else {
            Err("it is not a TrueType or OpenType font".into())
        }
    })
}

#[test]
fn a_font_list_loads_in_order_and_names_each_font_it_leaves_out() {
    let good = b"font".to_vec();
    let disk = files(&[
        ("Assets/Fonts/First.ttf", good.clone()),
        ("Assets/Fonts/Second.otf", good.clone()),
        ("Assets/Fonts/Broken.ttf", b"not a font".to_vec()),
    ]);
    let list: Vec<String> = [
        "Assets/Fonts/First.ttf",
        "Assets/Fonts/Missing.ttf",
        "Assets/Fonts/Broken.ttf",
        "Assets/Fonts/Second.otf",
        "../outside.ttf",
    ]
    .map(Into::into)
    .to_vec();
    let loaded = load_fakes(&list, |path, limit| {
        assert_eq!(limit, MAX_FONT_BYTES);
        disk.get(path)
            .cloned()
            .ok_or_else(|| "the file is missing".to_owned())
    });
    assert_eq!(
        loaded.fonts.paths().collect::<Vec<_>>(),
        ["Assets/Fonts/First.ttf", "Assets/Fonts/Second.otf"]
    );
    assert_eq!(loaded.problems.len(), 3, "{:?}", loaded.problems);
    assert!(loaded.problems[0].contains("Assets/Fonts/Missing.ttf"));
    assert!(loaded.problems[0].contains("missing"));
    assert!(loaded.problems[1].contains("Assets/Fonts/Broken.ttf"));
    assert!(loaded.problems[1].contains("not a TrueType"));
    assert!(loaded.problems[2].contains("../outside.ttf"));
    let many: Vec<String> = (0..MAX_FONTS + 2)
        .map(|_| "Assets/Fonts/First.ttf".to_owned())
        .collect();
    let loaded = load_fakes(&many, |path, _| Ok(disk[path].clone()));
    assert_eq!(loaded.fonts.paths().count(), MAX_FONTS);
    assert_eq!(loaded.problems.len(), 2);
}

/// Run one pass of a headless context.
fn pass(ctx: &egui::Context, mut run: impl FnMut(&egui::Context)) {
    let mut output = ctx.run_ui(RawInput::default(), |ui| run(ui.ctx()));
    output.textures_delta.clear();
}

/// A real font: the first of egui's built-in fonts, from the binary.
fn built_in_font() -> Vec<u8> {
    let definitions = FontDefinitions::default();
    let name = &definitions.families[&egui::FontFamily::Proportional][0];
    definitions.font_data[name].bytes().to_vec()
}

#[test]
fn a_real_font_passes_every_check() {
    let bytes = built_in_font();
    assert_eq!(check_font(&bytes), Ok(()));
    let loaded = load(&["Assets/Fonts/Real.ttf".into()], |_, _| Ok(bytes.clone()));
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    assert_eq!(loaded.fonts.bytes(), bytes.len());
}

#[test]
fn a_damaged_font_that_passes_the_header_check_never_takes_the_context_down() {
    // A font whose tables are filler passes the header check; the trial
    // either refuses it by name or it lays out without glyphs.
    let damaged = header(b"OTTO", &[b"cmap", b"head", b"hhea", b"CFF "]);
    assert_eq!(check_font(&damaged), Ok(()));
    let loaded = load(&["Assets/Damaged.otf".into()], |_, _| Ok(damaged.clone()));
    for problem in &loaded.problems {
        assert!(problem.contains("Assets/Damaged.otf"), "{problem}");
    }
    let ctx = egui::Context::default();
    let mut proportional = None;
    for _ in 0..3 {
        pass(&ctx, |ctx| {
            let family = loaded.fonts.family(ctx);
            proportional = Some(ctx.fonts(|fonts| {
                fonts.definitions().families[&egui::FontFamily::Proportional].clone()
            }));
            let galley = ctx.fonts_mut(|fonts| {
                fonts.layout_no_wrap(
                    "Play 日本".into(),
                    FontId::new(16.0, family),
                    egui::Color32::WHITE,
                )
            });
            assert!(galley.size().x >= 0.0);
        });
    }
    // The context's own families are unchanged.
    assert_eq!(
        proportional.unwrap(),
        FontDefinitions::default().families[&egui::FontFamily::Proportional]
    );
}

#[test]
fn no_fonts_keep_the_proportional_family_and_an_emptied_list_removes_them() {
    let ctx = egui::Context::default();
    let empty = GameFonts::default();
    pass(&ctx, |ctx| {
        assert_eq!(empty.family(ctx), egui::FontFamily::Proportional);
    });
    let good = built_in_font();
    let loaded = load(&["Assets/A.ttf".into()], |_, _| Ok(good.clone()));
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let mut family = None;
    for _ in 0..2 {
        pass(&ctx, |ctx| family = Some(loaded.fonts.family(ctx)));
    }
    assert_eq!(family, Some(egui::FontFamily::Name(FAMILY.into())));
    let emptied = load(&[], |_, _| unreachable!());
    for _ in 0..2 {
        pass(&ctx, |ctx| family = Some(emptied.fonts.family(ctx)));
    }
    assert_eq!(family, Some(egui::FontFamily::Proportional));
    pass(&ctx, |ctx| {
        ctx.fonts(|fonts| {
            assert!(!fonts
                .definitions()
                .font_data
                .keys()
                .any(|name| name.starts_with(FONT_PREFIX)));
        });
    });
}

/// A CJK font installed on this machine, found through fontconfig, or
/// `None` when there is none.
pub(crate) fn machine_cjk_font() -> Option<std::path::PathBuf> {
    let output = std::process::Command::new("fc-list")
        .args([":lang=ja", "file"])
        .output()
        .ok()?;
    let mut paths: Vec<_> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.trim().strip_suffix(':').map(str::trim))
        .filter(|path| {
            let lower = path.to_ascii_lowercase();
            FONT_EXTENSIONS
                .iter()
                .any(|extension| lower.ends_with(&format!(".{extension}")))
        })
        .map(std::path::PathBuf::from)
        .collect();
    // Prefer a regular sans-serif face, then the smallest file.
    paths.sort_by_key(|path| {
        let name = path.to_string_lossy().to_ascii_lowercase();
        (
            !(name.contains("sans") && name.contains("regular")),
            std::fs::metadata(path).map_or(u64::MAX, |meta| meta.len()),
        )
    });
    paths.into_iter().next()
}

const CJK_LINE: &str = "日本語のテキスト 中文 한국어";

#[test]
fn cjk_text_measures_as_glyphs_with_a_machine_font() {
    let Some(path) = machine_cjk_font() else {
        eprintln!("skipped cjk_text_measures_as_glyphs_with_a_machine_font: fc-list :lang=ja found no font");
        return;
    };
    eprintln!("cjk font: {}", path.display());
    let bytes = std::fs::read(&path).unwrap();
    let loaded = load(&["Assets/Fonts/Machine.ttc".into()], |_, _| {
        Ok(bytes.clone())
    });
    assert!(loaded.problems.is_empty(), "{:?}", loaded.problems);
    let ctx = egui::Context::default();
    let size = 20.0;
    let mut measured = None;
    for _ in 0..2 {
        pass(&ctx, |ctx| {
            let family = loaded.fonts.family(ctx);
            measured = Some(ctx.fonts_mut(|fonts| {
                let with = FontId::new(size, family.clone());
                let without = FontId::proportional(size);
                let cjk: String = CJK_LINE.chars().filter(|c| !c.is_whitespace()).collect();
                (
                    family,
                    fonts.has_glyphs(&with, &cjk),
                    fonts.has_glyphs(&without, &cjk),
                    fonts
                        .layout_no_wrap(cjk.clone(), with, egui::Color32::WHITE)
                        .size()
                        .x,
                    cjk.chars().count(),
                )
            }));
        });
    }
    let (family, with, without, width, count) = measured.unwrap();
    assert_eq!(family, egui::FontFamily::Name(FAMILY.into()));
    assert!(with, "the machine font has every glyph of the line");
    assert!(
        !without,
        "the built-in font has no CJK glyphs, so this test can fail"
    );
    // Full-width glyphs advance about one em each; boxes would not.
    let per_glyph = width / count as f32;
    assert!(
        (size * 0.8..=size * 1.2).contains(&per_glyph),
        "{per_glyph} per glyph at {size}"
    );
}

/// Measure the glyph atlas a CJK font fills. Run with `--ignored
/// --nocapture`; it prints the atlas size before and after drawing many
/// distinct characters.
#[test]
#[ignore]
fn measure_cjk_glyph_atlas_memory() {
    let Some(path) = machine_cjk_font() else {
        eprintln!("skipped: fc-list :lang=ja found no font");
        return;
    };
    let bytes = std::fs::read(&path).unwrap();
    let loaded = load(&["Assets/Fonts/Machine.ttc".into()], |_, _| {
        Ok(bytes.clone())
    });
    for (count, size) in [(500usize, 20.0f32), (3000, 20.0), (3000, 40.0)] {
        let ctx = egui::Context::default();
        let mut before = [0; 2];
        let mut after = [0; 2];
        for round in 0..3 {
            pass(&ctx, |ctx| {
                let family = loaded.fonts.family(ctx);
                if round == 1 {
                    before = ctx.fonts(|fonts| fonts.font_image_size());
                }
                if round == 2 {
                    let text: String = (0x4E00u32..)
                        .filter_map(char::from_u32)
                        .take(count)
                        .collect();
                    ctx.fonts_mut(|fonts| {
                        fonts.layout_no_wrap(text, FontId::new(size, family), egui::Color32::WHITE)
                    });
                    after = ctx.fonts(|fonts| fonts.font_image_size());
                }
            });
        }
        eprintln!(
            "font {} ({} bytes): {count} glyphs at {size} px: atlas {before:?} -> {after:?}, {} -> {} bytes at 4 bytes a pixel",
            path.display(),
            loaded.fonts.bytes(),
            before[0] * before[1] * 4,
            after[0] * after[1] * 4,
        );
    }
}
