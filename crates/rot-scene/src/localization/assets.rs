//! Pictures and sounds by language: `localized-assets.csv` at the project
//! root, an `asset` column of asset IDs and one column per language. A cell
//! names the asset used instead in that language. Components, scripts, saves
//! and messages always name the original; the replacement is picked when a
//! picture is drawn or a sound starts. The file is untrusted input, so every
//! size is bounded and no byte sequence panics.
use super::{push_cell, Reader, MAX_FILE_BYTES, MAX_KEYS, MAX_LANGUAGES, MAX_LANGUAGE_BYTES};
use crate::validate_id;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// The file name at the project root and at the build root.
pub const ASSETS_FILE: &str = "localized-assets.csv";

/// Languages in column order, and for each original asset one replacement
/// per language. An empty cell means the language has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LanguageAssets {
    pub languages: Vec<String>,
    pub rows: BTreeMap<String, Vec<String>>,
}

/// One change on the Localization page: each is one Undo step.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum LanguageAssetsEdit {
    AddAsset {
        asset: String,
    },
    RemoveAsset {
        asset: String,
    },
    /// An empty replacement clears the cell.
    SetReplacement {
        asset: String,
        language: String,
        replacement: String,
    },
}

impl LanguageAssetsEdit {
    /// Apply the change. `languages` are the project's, from `strings.csv`:
    /// a language gets its column when its first replacement is set.
    pub fn apply(self, table: &mut LanguageAssets, languages: &[String]) -> Result<bool, String> {
        match self {
            Self::AddAsset { asset } => {
                if table.languages.is_empty() {
                    if languages.is_empty() {
                        return Err("Add a language before adding an asset.".into());
                    }
                    for language in languages {
                        table.push_language(language)?;
                    }
                }
                table.insert_row(asset, vec![String::new(); table.languages.len()])?;
                Ok(true)
            }
            Self::RemoveAsset { asset } => table
                .rows
                .remove(&asset)
                .map(|_| true)
                .ok_or_else(|| format!("Asset {asset} is not in {ASSETS_FILE}.")),
            Self::SetReplacement {
                asset,
                language,
                replacement,
            } => table.set_replacement(&asset, &language, replacement, languages),
        }
    }
}

impl LanguageAssets {
    fn set_replacement(
        &mut self,
        asset: &str,
        language: &str,
        replacement: String,
        languages: &[String],
    ) -> Result<bool, String> {
        if !self.rows.contains_key(asset) {
            return Err(format!("Asset {asset} is not in {ASSETS_FILE}."));
        }
        if !replacement.is_empty() {
            check_id(&replacement)?;
        }
        let column = match self.languages.iter().position(|name| name == language) {
            Some(column) => column,
            None if !languages.iter().any(|name| name == language) => {
                return Err(format!("Language {language:?} does not exist."));
            }
            None if replacement.is_empty() => return Ok(false),
            None => {
                self.push_language(language)?;
                for cells in self.rows.values_mut() {
                    cells.push(String::new());
                }
                self.languages.len() - 1
            }
        };
        let cell = &mut self.rows.get_mut(asset).expect("checked above")[column];
        if *cell == replacement {
            return Ok(false);
        }
        *cell = replacement;
        Ok(true)
    }

    /// What `asset` is replaced with in `language`, as the file says it.
    pub fn replacement(&self, asset: &str, language: &str) -> Option<&str> {
        let column = self.languages.iter().position(|name| name == language)?;
        self.rows
            .get(asset)?
            .get(column)
            .map(String::as_str)
            .filter(|id| !id.is_empty())
    }

    /// Every other asset the file names for `asset`, in any language.
    pub fn replacements<'a>(&'a self, asset: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.rows
            .get(asset)
            .into_iter()
            .flatten()
            .map(String::as_str)
            .filter(move |id| !id.is_empty() && *id != asset)
    }

    /// Every asset the file names, originals and replacements, once each.
    pub fn assets(&self) -> BTreeSet<&str> {
        self.rows
            .iter()
            .flat_map(|(asset, cells)| std::iter::once(asset).chain(cells))
            .map(String::as_str)
            .filter(|id| !id.is_empty())
            .collect()
    }

    /// What a game showing `language` uses instead of each original: the
    /// language's own replacement, then the fallback language's.
    pub fn choices(&self, language: &str, fallback: Option<&str>) -> AssetChoices {
        let fallback = fallback.filter(|fallback| *fallback != language);
        AssetChoices(
            self.rows
                .keys()
                .filter_map(|asset| {
                    let mut wanted = Vec::new();
                    for language in std::iter::once(language).chain(fallback) {
                        if let Some(id) = self.replacement(asset, language) {
                            if !wanted.iter().any(|known| known == id) {
                                wanted.push(id.to_owned());
                            }
                        }
                    }
                    (!wanted.is_empty()).then(|| (asset.clone(), wanted))
                })
                .collect(),
        )
    }

    /// Read a table from the bytes of a file, checking the size and UTF-8.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(format!(
                "{ASSETS_FILE} is larger than {} MiB",
                MAX_FILE_BYTES / (1024 * 1024)
            ));
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|error| format!("{ASSETS_FILE} is not UTF-8 text: {error}"))?;
        let mut reader = Reader::new(ASSETS_FILE, text.strip_prefix('\u{feff}').unwrap_or(text));
        let mut table = Self::default();
        let mut header = false;
        while let Some((line, cells)) = reader.record()? {
            if cells.len() == 1 && cells[0].is_empty() {
                continue;
            }
            if header {
                table.read_row(cells)
            } else {
                header = true;
                table.read_header(&cells)
            }
            .map_err(|reason| format!("{ASSETS_FILE} line {line}: {reason}"))?;
        }
        if !header {
            return Err(format!("{ASSETS_FILE} is empty; it needs a header row"));
        }
        Ok(table)
    }

    fn read_header(&mut self, cells: &[String]) -> Result<(), String> {
        if cells[0].trim() != "asset" {
            return Err("the first column must be named asset".into());
        }
        if cells.len() == 1 {
            return Err("add a column for at least one language".into());
        }
        cells
            .iter()
            .skip(1)
            .try_for_each(|name| self.push_language(name.trim()))
    }

    fn push_language(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty() || name.len() > MAX_LANGUAGE_BYTES || name.contains('\0') {
            return Err(format!(
                "a language name must be 1 to {MAX_LANGUAGE_BYTES} bytes"
            ));
        }
        if self.languages.iter().any(|known| known == name) {
            return Err(format!("language {name:?} appears twice"));
        }
        if self.languages.len() >= MAX_LANGUAGES {
            return Err(format!("at most {MAX_LANGUAGES} languages"));
        }
        self.languages.push(name.to_owned());
        Ok(())
    }

    fn read_row(&mut self, cells: Vec<String>) -> Result<(), String> {
        let width = self.languages.len();
        if cells.len() > width + 1 {
            return Err(format!(
                "{} cells but the header has {}",
                cells.len(),
                width + 1
            ));
        }
        let mut cells: Vec<String> = cells.iter().map(|cell| cell.trim().to_owned()).collect();
        cells.resize(width + 1, String::new());
        let asset = cells.remove(0);
        for id in cells.iter().filter(|id| !id.is_empty()) {
            check_id(id)?;
        }
        self.insert_row(asset, cells)
    }

    fn insert_row(&mut self, asset: String, cells: Vec<String>) -> Result<(), String> {
        check_id(&asset)?;
        if self.rows.len() >= MAX_KEYS {
            return Err(format!("at most {MAX_KEYS} assets"));
        }
        if self.rows.contains_key(&asset) {
            return Err(format!("asset {asset} appears twice"));
        }
        self.rows.insert(asset, cells);
        Ok(())
    }

    /// The table as CSV with LF line ends, one line per original in ID order.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("asset");
        for language in &self.languages {
            out.push(',');
            push_cell(&mut out, language);
        }
        out.push('\n');
        for (asset, cells) in &self.rows {
            push_cell(&mut out, asset);
            for column in 0..self.languages.len() {
                out.push(',');
                push_cell(&mut out, cells.get(column).map_or("", String::as_str));
            }
            out.push('\n');
        }
        out
    }
}

fn check_id(id: &str) -> Result<(), String> {
    validate_id(id).map_err(|_| format!("{id:?} is not an asset ID"))
}

/// The assets one language uses instead of the originals, in the order to
/// try them. Empty for a project without the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetChoices(BTreeMap<String, Vec<String>>);

impl AssetChoices {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The asset to use for `asset`: the first choice that `fits`, which
    /// says whether it is loaded and of the same kind, or the original. A
    /// choice's own entry is never followed.
    pub fn pick<'a>(&'a self, asset: &'a str, mut fits: impl FnMut(&str) -> bool) -> &'a str {
        self.0
            .get(asset)
            .and_then(|wanted| wanted.iter().find(|id| *id == asset || fits(id)))
            .map_or(asset, String::as_str)
    }

    /// Each replaced asset and what to try for it.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.0
            .iter()
            .map(|(asset, wanted)| (asset.as_str(), wanted.as_slice()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> LanguageAssets {
        LanguageAssets::parse_bytes(text.as_bytes()).unwrap()
    }

    fn error(text: &str) -> String {
        LanguageAssets::parse_bytes(text.as_bytes()).unwrap_err()
    }

    #[test]
    fn a_table_reads_and_writes_the_same_text() {
        let text = "asset,en,fr\nsign,,sign-fr\nwelcome,welcome-en,welcome-fr\n";
        let table = ok(text);
        assert_eq!(table.languages, ["en", "fr"]);
        assert_eq!(table.replacement("sign", "fr"), Some("sign-fr"));
        assert_eq!(table.replacement("sign", "en"), None);
        assert_eq!(table.replacement("sign", "ja"), None);
        assert_eq!(table.to_csv(), text);
        // A byte order mark, CRLF, spaces, blank lines and short rows, as a
        // spreadsheet writes them.
        assert_eq!(
            ok("\u{feff}asset , en,fr\r\n\r\nsign, ,sign-fr\r\nwelcome,welcome-en,welcome-fr\r\n"),
            table
        );
        assert_eq!(
            ok("asset,en,fr\nsign\n").rows["sign"],
            [String::new(), String::new()]
        );
    }

    #[test]
    fn a_broken_file_names_itself_and_the_line() {
        for (text, wanted) in [
            ("", "localized-assets.csv is empty; it needs a header row"),
            (
                "key,en\n",
                "localized-assets.csv line 1: the first column must be named asset",
            ),
            (
                "asset\n",
                "localized-assets.csv line 1: add a column for at least one language",
            ),
            (
                "asset,en,en\n",
                "localized-assets.csv line 1: language \"en\" appears twice",
            ),
            (
                "asset,en\na,b,c\n",
                "localized-assets.csv line 2: 3 cells but the header has 2",
            ),
            (
                "asset,en\na,b\na,c\n",
                "localized-assets.csv line 3: asset a appears twice",
            ),
            (
                "asset,en\na,Assets/b.png\n",
                "localized-assets.csv line 2: \"Assets/b.png\" is not an asset ID",
            ),
            (
                "asset,en\n,b\n",
                "localized-assets.csv line 2: \"\" is not an asset ID",
            ),
            (
                "asset,en\n\"a,b\n",
                "localized-assets.csv line 2: a quoted cell is never closed",
            ),
        ] {
            assert_eq!(error(text), wanted, "{text:?}");
        }
        assert!(LanguageAssets::parse_bytes(&[0xff, 0xfe])
            .unwrap_err()
            .starts_with("localized-assets.csv is not UTF-8 text"));
        assert_eq!(
            LanguageAssets::parse_bytes(&vec![b'a'; MAX_FILE_BYTES + 1]).unwrap_err(),
            "localized-assets.csv is larger than 4 MiB"
        );
    }

    #[test]
    fn the_limits_are_those_of_the_string_table() {
        let columns = |count: usize| {
            (0..count).fold("asset".to_owned(), |text, index| format!("{text},l{index}"))
        };
        assert_eq!(ok(&columns(MAX_LANGUAGES)).languages.len(), MAX_LANGUAGES);
        assert!(error(&columns(MAX_LANGUAGES + 1)).ends_with("at most 64 languages"));
        let rows = |count: usize| {
            (0..count).fold("asset,en\n".to_owned(), |text, index| {
                format!("{text}a{index}\n")
            })
        };
        assert_eq!(ok(&rows(MAX_KEYS)).rows.len(), MAX_KEYS);
        assert!(error(&rows(MAX_KEYS + 1)).ends_with("at most 4096 assets"));
    }

    #[test]
    fn a_language_is_tried_before_the_fallback_and_then_the_original() {
        let table = ok("asset,en,fr,de\nsign,sign-en,sign-fr,\ncue,cue-en,,\nplain,,,\n");
        let all = |_: &str| true;
        let fr = table.choices("fr", Some("en"));
        assert_eq!(fr.pick("sign", all), "sign-fr");
        assert_eq!(fr.pick("cue", all), "cue-en");
        assert_eq!(fr.pick("plain", all), "plain");
        assert_eq!(fr.pick("other", all), "other");
        // A choice that is not loaded, or of another kind, is passed over.
        assert_eq!(fr.pick("sign", |id| id != "sign-fr"), "sign-en");
        assert_eq!(fr.pick("sign", |_| false), "sign");
        // No fallback, the fallback itself, and a language with no column.
        assert_eq!(table.choices("fr", None).pick("cue", all), "cue");
        assert_eq!(table.choices("en", Some("en")).pick("sign", all), "sign-en");
        assert_eq!(table.choices("ja", Some("en")).pick("sign", all), "sign-en");
        assert!(table.choices("ja", None).is_empty());
        assert!(LanguageAssets::default()
            .choices("en", Some("fr"))
            .is_empty());
    }

    #[test]
    fn a_language_can_keep_the_original_over_the_fallback() {
        let table = ok("asset,en,fr\nsign,sign-en,sign\n");
        let fr = table.choices("fr", Some("en"));
        // The original always fits: it is what the scene asked for.
        assert_eq!(fr.pick("sign", |id| id != "sign"), "sign");
        assert_eq!(table.replacements("sign").collect::<Vec<_>>(), ["sign-en"]);
    }

    #[test]
    fn a_replacement_with_its_own_entry_is_not_followed() {
        let table = ok("asset,fr\na,b\nb,c\nc,a\n");
        let fr = table.choices("fr", None);
        assert_eq!(fr.pick("a", |_| true), "b");
        assert_eq!(fr.pick("b", |_| true), "c");
        assert_eq!(fr.pick("c", |_| true), "a");
    }

    #[test]
    fn edits_add_clear_and_remove_and_report_a_change() {
        let languages = ["en".to_owned(), "fr".to_owned()];
        let mut table = LanguageAssets::default();
        let set = |table: &mut LanguageAssets, language: &str, replacement: &str| {
            LanguageAssetsEdit::SetReplacement {
                asset: "sign".into(),
                language: language.into(),
                replacement: replacement.into(),
            }
            .apply(table, &languages)
        };
        assert!(set(&mut table, "fr", "sign-fr").is_err());
        let add = LanguageAssetsEdit::AddAsset {
            asset: "sign".into(),
        };
        assert!(add.clone().apply(&mut table, &[]).is_err());
        assert_eq!(add.clone().apply(&mut table, &languages), Ok(true));
        assert!(add.apply(&mut table, &languages).is_err());
        assert_eq!(table.to_csv(), "asset,en,fr\nsign,,\n");
        assert_eq!(set(&mut table, "fr", "sign-fr"), Ok(true));
        assert_eq!(set(&mut table, "fr", "sign-fr"), Ok(false));
        assert!(set(&mut table, "fr", "not an id").is_err());
        assert!(set(&mut table, "de", "sign-de").is_err());
        assert_eq!(table.to_csv(), "asset,en,fr\nsign,,sign-fr\n");
        assert_eq!(set(&mut table, "fr", ""), Ok(true));
        // A language added to strings.csv later gets its column when used.
        table.languages.truncate(1);
        table.rows.values_mut().for_each(|cells| cells.truncate(1));
        assert_eq!(set(&mut table, "fr", ""), Ok(false));
        assert_eq!(set(&mut table, "fr", "sign-fr"), Ok(true));
        assert_eq!(table.to_csv(), "asset,en,fr\nsign,,sign-fr\n");
        let remove = LanguageAssetsEdit::RemoveAsset {
            asset: "sign".into(),
        };
        assert_eq!(remove.clone().apply(&mut table, &languages), Ok(true));
        assert!(remove.apply(&mut table, &languages).is_err());
        assert_eq!(table.to_csv(), "asset,en,fr\n");
    }
}
