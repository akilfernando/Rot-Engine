//! Fonts for game text: the project's ordered list from Project Settings →
//! Localization. A character the first font lacks comes from the next, then
//! from the built-in font. Font files are untrusted input: their count and
//! size are bounded, a file that cannot be read is named and left out, and
//! nothing here panics on a font's bytes.
use crate::egui;
use egui::epaint::text::{FontData, FontDefinitions, FontFamily};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

pub use rot_scene::localization::{FONT_EXTENSIONS, MAX_FONTS};

/// The largest font file read, in bytes.
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;
const FAMILY: &str = "rot-game-text";
const FONT_PREFIX: &str = "rot-game-font:";

/// The fonts a game draws its text with, already checked.
#[derive(Clone, Debug, Default)]
pub struct GameFonts {
    fonts: Vec<(String, Arc<FontData>)>,
    identity: u64,
}

/// Fonts loaded from a list, and the problems with the ones left out.
#[derive(Debug, Default)]
pub struct LoadedFonts {
    pub fonts: Arc<GameFonts>,
    pub problems: Vec<String>,
}

impl GameFonts {
    pub fn is_empty(&self) -> bool {
        self.fonts.is_empty()
    }

    /// The files in use, in order.
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.fonts.iter().map(|(path, _)| path.as_str())
    }

    /// The bytes held for the fonts.
    pub fn bytes(&self) -> usize {
        self.fonts.iter().map(|(_, data)| data.bytes().len()).sum()
    }

    /// The family game text uses in `ctx`. The first call after the list
    /// changes installs the fonts beside the context's own; the context's
    /// own families are left as they are. Text uses the proportional family
    /// while there are no fonts or until they are installed.
    pub fn family(&self, ctx: &egui::Context) -> FontFamily {
        let id = egui::Id::unique(FAMILY);
        let installed = ctx.data(|data| data.get_temp::<u64>(id));
        if installed.unwrap_or(0) != self.identity {
            if self.fonts.is_empty() && installed.is_none() {
                return FontFamily::Proportional;
            }
            let mut definitions = ctx.fonts(|fonts| fonts.definitions().clone());
            self.apply(&mut definitions);
            ctx.set_fonts(definitions);
            ctx.data_mut(|data| data.insert_temp(id, self.identity));
        }
        let family = FontFamily::Name(FAMILY.into());
        if !self.fonts.is_empty()
            && ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family))
        {
            family
        } else {
            FontFamily::Proportional
        }
    }

    /// Install the game family in an existing set of fonts. The project list
    /// comes first, then the context's proportional fallbacks.
    pub fn apply(&self, definitions: &mut FontDefinitions) {
        definitions
            .font_data
            .retain(|name, _| !name.starts_with(FONT_PREFIX));
        let family = FontFamily::Name(FAMILY.into());
        definitions.families.remove(&family);
        if self.fonts.is_empty() {
            return;
        }
        let mut names = Vec::with_capacity(self.fonts.len() + 3);
        for (index, (path, data)) in self.fonts.iter().enumerate() {
            let name = format!("{FONT_PREFIX}{index}:{path}");
            definitions.font_data.insert(name.clone(), data.clone());
            names.push(name);
        }
        let built_in = FontDefinitions::default();
        names.extend(
            built_in
                .families
                .get(&FontFamily::Proportional)
                .into_iter()
                .flatten()
                .filter(|name| definitions.font_data.contains_key(*name))
                .cloned(),
        );
        // One family per font: that font first, then the rest of the list
        // in order, then the built-in fonts.
        definitions.families.retain(
            |family, _| !matches!(family, FontFamily::Name(name) if name.starts_with(FONT_PREFIX)),
        );
        for index in 0..self.fonts.len() {
            let mut own = Vec::with_capacity(names.len());
            own.push(names[index].clone());
            own.extend(
                names
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .map(|(_, name)| name.clone()),
            );
            definitions.families.insert(
                FontFamily::Name(format!("{FONT_PREFIX}{index}").into()),
                own,
            );
        }
        definitions.families.insert(family, names);
    }

    /// The family for a Text whose Font is `path`: the default family for
    /// an empty path, that font's own family for one in the list, and
    /// `None` for a path not in the list.
    pub fn family_for(&self, ctx: &egui::Context, path: &str) -> Option<FontFamily> {
        let default = self.family(ctx);
        if path.is_empty() {
            return Some(default);
        }
        let index = self.fonts.iter().position(|(listed, _)| listed == path)?;
        let family = FontFamily::Name(format!("{FONT_PREFIX}{index}").into());
        Some(
            if ctx.fonts(|fonts| fonts.definitions().families.contains_key(&family)) {
                family
            } else {
                default
            },
        )
    }
}

/// Read and check the listed fonts. `read` gets a project-relative path and
/// returns the file's bytes, at most [`MAX_FONT_BYTES`]. A font that cannot
/// be read or is not a font is left out and named in a problem.
pub fn load(
    paths: &[String],
    read: impl FnMut(&str, usize) -> Result<Vec<u8>, String>,
) -> LoadedFonts {
    load_checked(paths, read, |data| {
        check_font(data.bytes())?;
        trial(data)
    })
}

fn load_checked(
    paths: &[String],
    mut read: impl FnMut(&str, usize) -> Result<Vec<u8>, String>,
    check: impl Fn(&Arc<FontData>) -> Result<(), String>,
) -> LoadedFonts {
    static IDENTITY: AtomicU64 = AtomicU64::new(1);
    let mut loaded = LoadedFonts::default();
    let mut fonts = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        if index >= MAX_FONTS {
            loaded.problems.push(format!(
                "Only the first {MAX_FONTS} fonts are used; {path} was left out."
            ));
            continue;
        }
        let result = rot_scene::localization::validate_font_path(path)
            .and_then(|()| read(path, MAX_FONT_BYTES))
            .and_then(|bytes| {
                if bytes.len() > MAX_FONT_BYTES {
                    return Err(format!(
                        "it is larger than {} MiB",
                        MAX_FONT_BYTES / (1024 * 1024)
                    ));
                }
                let data = Arc::new(FontData::from_owned(bytes));
                check(&data)?;
                Ok(data)
            });
        match result {
            Ok(data) => fonts.push((path.clone(), data)),
            Err(error) => loaded
                .problems
                .push(format!("Font {path} is not used: {error}")),
        }
    }
    loaded.fonts = Arc::new(GameFonts {
        fonts,
        identity: IDENTITY.fetch_add(1, Ordering::Relaxed),
    });
    loaded
}

/// Check that bytes are a TrueType or OpenType font, or a collection whose
/// first font is one, with a character map. These are the checks egui's font
/// reader makes before it would refuse a font, so a font that passes can be
/// installed without failing.
pub fn check_font(bytes: &[u8]) -> Result<(), String> {
    const TRUETYPE: u32 = 0x0001_0000;
    const OPENTYPE: u32 = u32::from_be_bytes(*b"OTTO");
    const APPLE: u32 = u32::from_be_bytes(*b"true");
    const COLLECTION: u32 = u32::from_be_bytes(*b"ttcf");
    let not_a_font = || "it is not a TrueType or OpenType font".to_owned();
    let u32_at = |offset: usize| -> Option<u32> {
        let end = offset.checked_add(4)?;
        Some(u32::from_be_bytes(bytes.get(offset..end)?.try_into().ok()?))
    };
    let u16_at = |offset: usize| -> Option<u16> {
        let end = offset.checked_add(2)?;
        Some(u16::from_be_bytes(bytes.get(offset..end)?.try_into().ok()?))
    };
    if bytes.len() > MAX_FONT_BYTES {
        return Err(format!(
            "it is larger than {} MiB",
            MAX_FONT_BYTES / (1024 * 1024)
        ));
    }
    let mut directory = 0usize;
    if u32_at(0).ok_or_else(not_a_font)? == COLLECTION {
        let count = u32_at(8).ok_or_else(not_a_font)?;
        if count == 0 {
            return Err("the collection has no fonts".into());
        }
        directory = u32_at(12).ok_or_else(not_a_font)? as usize;
    }
    let version = u32_at(directory).ok_or_else(not_a_font)?;
    if ![TRUETYPE, OPENTYPE, APPLE].contains(&version) {
        return Err(not_a_font());
    }
    let tables = usize::from(u16_at(directory + 4).ok_or_else(not_a_font)?);
    let records = directory + 12;
    if tables == 0 || records + tables * 16 > bytes.len() {
        return Err("its table directory is damaged".into());
    }
    // A table's offset, when its record is whole and it lies in the file.
    let table = |wanted: &[u8; 4], least: usize| {
        (0..tables).find_map(|index| {
            let record = records + index * 16;
            let (tag, offset, length) =
                (u32_at(record)?, u32_at(record + 8)?, u32_at(record + 12)?);
            let (offset, length) = (offset as usize, length as usize);
            (tag == u32::from_be_bytes(*wanted)
                && offset > 0
                && length >= least
                && offset.checked_add(length)? <= bytes.len())
            .then_some(offset)
        })
    };
    if table(b"cmap", 4).is_none() {
        return Err("it has no character map".into());
    }
    // The size of the font's design grid, which every glyph is scaled by.
    let units_per_em = table(b"head", 54).and_then(|head| u16_at(head + 18));
    if !units_per_em.is_some_and(|units| (16..=16384).contains(&units)) {
        return Err("its header is damaged".into());
    }
    Ok(())
}

/// Install the font alone in a scratch context and lay out text with it, so
/// a font the checks above miss fails here and is named, not in the game.
fn trial(data: &Arc<FontData>) -> Result<(), String> {
    let attempt = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let ctx = egui::Context::default();
        let mut definitions = FontDefinitions::default();
        definitions.font_data.insert("trial".into(), data.clone());
        let family = FontFamily::Name("trial".into());
        definitions
            .families
            .insert(family.clone(), vec!["trial".into()]);
        ctx.set_fonts(definitions);
        for _ in 0..2 {
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.ctx().fonts_mut(|fonts| {
                    fonts.layout_no_wrap(
                        "Aa0 éß あ中한 ".into(),
                        egui::FontId::new(16.0, family.clone()),
                        egui::Color32::WHITE,
                    )
                });
            });
            output.textures_delta.clear();
        }
    }));
    attempt.map_err(|_| "it could not be read as a font".to_owned())
}

#[cfg(test)]
#[path = "game_fonts_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "game_fonts_choice_tests.rs"]
mod choice_tests;
