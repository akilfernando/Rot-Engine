//! Which language a game starts in: the project's default and fallback, and
//! the match between the system's languages and the string table's columns.
use super::direction::LanguageDirection;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Project Settings → Localization. Every field is optional and left out of
/// the project file when unset, so a project that sets none saves as before.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalizationSettings {
    /// The column shown when no system language matches. Unset: the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_language: Option<String>,
    /// The column a key falls back to when the shown language has no
    /// string for it. Unset: the Text's authored text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_language: Option<String>,
    /// Font files for game text, in order: a character the first lacks
    /// comes from the next, then from the built-in font. Paths are relative
    /// to the project, such as `Assets/Fonts/NotoSansJP.ttf`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<String>,
    /// Which way a column's language reads, for those whose tag does not
    /// say it right.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub directions: BTreeMap<String, LanguageDirection>,
}

/// At most this many fonts are listed.
pub const MAX_FONTS: usize = 8;
/// The font files that can be listed.
pub const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc"];
const MAX_FONT_PATH_BYTES: usize = 512;

/// Check a listed font's path: relative, inside the project, with a font
/// file's extension. Reading the file is the host's job.
pub fn validate_font_path(path: &str) -> Result<(), String> {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    if path.is_empty()
        || path.len() > MAX_FONT_PATH_BYTES
        || path.starts_with('/')
        || path.contains(['\\', '\0', ':'])
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
    {
        return Err(
            "the path must be a file inside the project, such as Assets/Fonts/Name.ttf".into(),
        );
    }
    if !extension.is_some_and(|extension| FONT_EXTENSIONS.contains(&extension.as_str())) {
        return Err("only .ttf, .otf and .ttc files are fonts".into());
    }
    Ok(())
}

impl LocalizationSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        let own = [
            ("Default language", self.default_language.as_ref()),
            ("Fallback language", self.fallback_language.as_ref()),
        ];
        let directions = self.directions.keys().map(|name| ("Direction", Some(name)));
        for (field, value) in own.into_iter().chain(directions) {
            if let Some(value) = value {
                if value.is_empty()
                    || value.len() > super::MAX_LANGUAGE_BYTES
                    || value.trim() != value
                    || value.contains('\0')
                {
                    return Err(format!(
                        "{field} must be a language name of 1 to {} bytes",
                        super::MAX_LANGUAGE_BYTES
                    ));
                }
            }
        }
        if self.directions.len() > super::MAX_LANGUAGES {
            return Err(format!(
                "At most {} languages can have a direction",
                super::MAX_LANGUAGES
            ));
        }
        if self.fonts.len() > MAX_FONTS {
            return Err(format!("At most {MAX_FONTS} fonts can be listed"));
        }
        for (index, path) in self.fonts.iter().enumerate() {
            validate_font_path(path).map_err(|error| format!("Font {path}: {error}"))?;
            if self.fonts[..index].contains(path) {
                return Err(format!("Font {path} is listed twice"));
            }
        }
        Ok(())
    }

    /// The language a fresh run starts in: the first of the system's
    /// languages that matches a column, else the default language when it is
    /// a column, else the first column. `None` for a table with no columns.
    pub fn start_language<S: AsRef<str>>(
        &self,
        columns: &[String],
        system: &[S],
    ) -> Option<String> {
        best_column(columns, system)
            .or_else(|| {
                let default = self.default_language.as_deref()?;
                columns.iter().position(|name| name == default)
            })
            .or_else(|| (!columns.is_empty()).then_some(0))
            .map(|column| columns[column].clone())
    }

    /// Whether a language reads from right to left: as set here, else from
    /// its tag. No language reads from left to right.
    pub fn right_to_left(&self, language: &str) -> bool {
        super::direction::right_to_left(&self.directions, language)
    }

    /// The fallback language when it is set and is one of the columns.
    pub fn fallback<'a>(&self, languages: impl IntoIterator<Item = &'a String>) -> Option<String> {
        let fallback = self.fallback_language.as_ref()?;
        languages
            .into_iter()
            .any(|name| name == fallback)
            .then(|| fallback.clone())
    }
}

/// A language tag such as `en`, `en-GB`, `pt_BR` or `zh-Hans`: a language of
/// two or three letters, then optionally a four-letter script and a region of
/// two letters or three digits, separated by `-` or `_`. Case does not
/// matter. Later parts (variants, extensions), an encoding (`.UTF-8`) and a
/// modifier (`@euro`) are ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LanguageTag {
    pub language: String,
    pub script: Option<String>,
    pub region: Option<String>,
}

impl LanguageTag {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let end = text.find(['.', '@']).unwrap_or(text.len());
        let mut parts = text[..end].split(['-', '_']);
        let language = parts.next()?;
        if !(2..=3).contains(&language.len()) || !language.bytes().all(|b| b.is_ascii_alphabetic())
        {
            return None;
        }
        let mut tag = Self {
            language: language.to_ascii_lowercase(),
            script: None,
            region: None,
        };
        let mut next = parts.next();
        if let Some(script) =
            next.filter(|part| part.len() == 4 && part.bytes().all(|b| b.is_ascii_alphabetic()))
        {
            let mut script = script.to_ascii_lowercase();
            script[..1].make_ascii_uppercase();
            tag.script = Some(script);
            next = parts.next();
        }
        if let Some(region) = next.filter(|part| {
            part.len() == 2 && part.bytes().all(|b| b.is_ascii_alphabetic())
                || part.len() == 3 && part.bytes().all(|b| b.is_ascii_digit())
        }) {
            tag.region = Some(region.to_ascii_uppercase());
        } else if next.is_some_and(str::is_empty) {
            return None;
        }
        Some(tag)
    }

    /// The tag in its usual form, such as `pt-BR` or `zh-Hant-TW`.
    pub fn canonical(&self) -> String {
        let mut out = self.language.clone();
        for part in [&self.script, &self.region].into_iter().flatten() {
            out.push('-');
            out.push_str(part);
        }
        out
    }

    /// The script, or the one a Chinese region implies: Traditional for
    /// Taiwan, Hong Kong and Macao, Simplified otherwise.
    fn effective_script(&self) -> Option<&str> {
        if let Some(script) = &self.script {
            return Some(script);
        }
        let traditional = matches!(self.region.as_deref(), Some("TW" | "HK" | "MO"));
        (self.language == "zh").then_some(if traditional { "Hant" } else { "Hans" })
    }

    fn same_language(&self, other: &Self) -> bool {
        self.language == other.language && self.effective_script() == other.effective_script()
    }
}

/// The column that best matches the system's languages, trying each system
/// language in order: first a column with the same tag, then one with the
/// same language and script (a column with no region before one with
/// another region, then in column order). Column names that are not tags
/// never match.
pub fn best_column<S: AsRef<str>>(columns: &[String], system: &[S]) -> Option<usize> {
    let tags: Vec<_> = columns
        .iter()
        .map(|name| LanguageTag::parse(name))
        .collect();
    for wanted in system
        .iter()
        .filter_map(|text| LanguageTag::parse(text.as_ref()))
    {
        let candidates = || {
            tags.iter()
                .enumerate()
                .filter_map(|(index, tag)| Some((index, tag.as_ref()?)))
                .filter(|(_, tag)| tag.same_language(&wanted))
        };
        if let Some((index, _)) = candidates().find(|(_, tag)| tag.region == wanted.region) {
            return Some(index);
        }
        if let Some((index, _)) = candidates().find(|(_, tag)| tag.region.is_none()) {
            return Some(index);
        }
        if let Some((index, _)) = candidates().next() {
            return Some(index);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn pick(names: &[&str], system: &[&str]) -> Option<&'static str> {
        let columns = columns(names);
        best_column(&columns, system).map(|index| {
            let name: &'static str = Box::leak(columns[index].clone().into_boxed_str());
            name
        })
    }

    #[test]
    fn tags_parse_in_any_case_and_separator() {
        let tag = LanguageTag::parse("pt_br.UTF-8").unwrap();
        assert_eq!(tag.canonical(), "pt-BR");
        assert_eq!(
            LanguageTag::parse("ZH-hant-tw").unwrap().canonical(),
            "zh-Hant-TW"
        );
        assert_eq!(LanguageTag::parse("es-419").unwrap().canonical(), "es-419");
        assert_eq!(
            LanguageTag::parse("ca-ES-valencia").unwrap().canonical(),
            "ca-ES"
        );
        assert_eq!(
            LanguageTag::parse("de_DE@euro").unwrap().canonical(),
            "de-DE"
        );
        for not_a_tag in ["English", "Français", "e", "", "C", "en-", "日本語", "12"] {
            assert_eq!(LanguageTag::parse(not_a_tag), None, "{not_a_tag}");
        }
    }

    /// The language match table: columns, the system's languages, the pick.
    #[test]
    fn language_match_table() {
        let table: &[(&[&str], &[&str], Option<&str>)] = &[
            // Exact tag, in any case or separator.
            (&["en", "fr"], &["fr"], Some("fr")),
            (&["en-US", "pt-BR"], &["pt_BR"], Some("pt-BR")),
            (&["en", "pt_br"], &["pt-BR"], Some("pt_br")),
            // The same language with another region: a bare column first.
            (&["en", "pt-PT", "pt"], &["pt-BR"], Some("pt")),
            (&["en", "pt-PT"], &["pt-BR"], Some("pt-PT")),
            (&["en-GB", "en-US"], &["en"], Some("en-GB")),
            (&["en-GB", "en-US"], &["en-AU"], Some("en-GB")),
            // Exact beats another region in the same system language.
            (&["fr-FR", "fr-CA"], &["fr-CA"], Some("fr-CA")),
            // The first system language that matches wins over later exact.
            (&["en-US", "fr-FR"], &["fr-CA", "en-US"], Some("fr-FR")),
            (&["en", "de"], &["ja", "de"], Some("de")),
            // Scripts must agree; a Chinese region implies its script.
            (&["zh-Hans", "zh-Hant"], &["zh_TW"], Some("zh-Hant")),
            (&["zh-Hans", "zh-Hant"], &["zh_CN"], Some("zh-Hans")),
            (&["zh-Hans", "zh-Hant"], &["zh-HK"], Some("zh-Hant")),
            (&["zh-Hant"], &["zh-CN"], None),
            (&["zh"], &["zh-SG"], Some("zh")),
            (&["sr-Latn"], &["sr-Cyrl"], None),
            // Names that are not tags never match.
            (&["English", "Français"], &["fr", "en"], None),
            (&["English", "fr"], &["en", "fr"], Some("fr")),
            // Nothing to match.
            (&["en", "fr"], &[], None),
            (&["en", "fr"], &["ja"], None),
            (&[], &["en"], None),
        ];
        for (names, system, expected) in table {
            assert_eq!(pick(names, system), *expected, "{names:?} {system:?}");
        }
    }

    #[test]
    fn default_and_start_language() {
        let names = columns(&["en", "fr", "ja"]);
        let none: &[&str] = &[];
        let unset = LocalizationSettings::default();
        assert_eq!(unset.start_language(&names, none).as_deref(), Some("en"));
        let default = LocalizationSettings {
            default_language: Some("fr".into()),
            fallback_language: Some("en".into()),
            ..Default::default()
        };
        assert_eq!(default.start_language(&names, none).as_deref(), Some("fr"));
        assert_eq!(
            default.start_language(&names, &["ja_JP"]).as_deref(),
            Some("ja")
        );
        assert_eq!(
            default.start_language(&names, &["de"]).as_deref(),
            Some("fr")
        );
        let missing = LocalizationSettings {
            default_language: Some("de".into()),
            fallback_language: Some("de".into()),
            ..Default::default()
        };
        assert_eq!(missing.start_language(&names, none).as_deref(), Some("en"));
        assert_eq!(missing.fallback(&names), None);
        assert_eq!(default.fallback(&names).as_deref(), Some("en"));
        assert_eq!(default.start_language(&[], &["en"]), None);
    }

    #[test]
    fn a_language_can_be_given_a_direction() {
        let settings: LocalizationSettings = serde_json::from_str(
            r#"{"directions":{"Arabic":"right_to_left","he":"left_to_right","fa":"automatic"}}"#,
        )
        .unwrap();
        assert_eq!(settings.validate(), Ok(()));
        for (language, right_to_left) in [
            ("Arabic", true),
            ("he", false),
            ("fa", true),
            ("ar", true),
            ("en", false),
            ("", false),
        ] {
            assert_eq!(
                settings.right_to_left(language),
                right_to_left,
                "{language}"
            );
        }
        let named = |name: &str| LocalizationSettings {
            directions: [(name.to_owned(), LanguageDirection::RightToLeft)].into(),
            ..Default::default()
        };
        assert!(named(" ar").validate().unwrap_err().contains("Direction"));
        let many = LocalizationSettings {
            directions: (0..=super::super::MAX_LANGUAGES)
                .map(|n| (format!("l{n}"), LanguageDirection::RightToLeft))
                .collect(),
            ..Default::default()
        };
        assert!(many.validate().unwrap_err().contains("At most"));
    }

    #[test]
    fn settings_save_nothing_when_unset_and_check_their_names() {
        assert_eq!(
            serde_json::to_string(&LocalizationSettings::default()).unwrap(),
            "{}"
        );
        assert!(LocalizationSettings::default().is_default());
        let bad = LocalizationSettings {
            default_language: Some(" en".into()),
            ..Default::default()
        };
        assert!(bad.validate().is_err());
        let long = LocalizationSettings {
            default_language: None,
            fallback_language: Some("x".repeat(33)),
            ..Default::default()
        };
        assert!(long.validate().is_err());
        let fonts = |paths: &[&str]| LocalizationSettings {
            fonts: paths.iter().map(|path| (*path).to_owned()).collect(),
            ..Default::default()
        };
        let listed = fonts(&["Assets/Fonts/A.ttf", "Assets/B.OTF", "Assets/C.ttc"]);
        assert_eq!(listed.validate(), Ok(()));
        assert_eq!(
            serde_json::to_string(&listed).unwrap(),
            r#"{"fonts":["Assets/Fonts/A.ttf","Assets/B.OTF","Assets/C.ttc"]}"#
        );
        for (paths, error) in [
            (&["/etc/a.ttf"][..], "inside the project"),
            (&["Assets/../a.ttf"], "inside the project"),
            (&["Assets\\a.ttf"], "inside the project"),
            (&["C:/a.ttf"], "inside the project"),
            (&["Assets//a.ttf"], "inside the project"),
            (&[""], "inside the project"),
            (&["Assets/a.woff2"], "only .ttf, .otf and .ttc"),
            (&["Assets/a"], "only .ttf, .otf and .ttc"),
            (&["Assets/a.ttf", "Assets/a.ttf"], "listed twice"),
        ] {
            let failure = fonts(paths).validate().unwrap_err();
            assert!(failure.contains(error), "{paths:?}: {failure}");
        }
        let many: Vec<String> = (0..=MAX_FONTS).map(|n| format!("Assets/{n}.ttf")).collect();
        let many = LocalizationSettings {
            fonts: many,
            ..Default::default()
        };
        assert!(many.validate().unwrap_err().contains("At most 8"));
        assert!(serde_json::from_str::<LocalizationSettings>(r#"{"other":1}"#).is_err());
    }
}
