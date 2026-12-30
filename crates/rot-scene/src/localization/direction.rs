//! Which way a language reads, and whether a text holds letters that run
//! from right to left.
use super::LanguageTag;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A language's direction in Project Settings → Localization.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LanguageDirection {
    /// From the language's tag: Arabic, Hebrew, Persian, Urdu and the others
    /// of [`reads_right_to_left`] are right to left, the rest left to right.
    #[default]
    Automatic,
    LeftToRight,
    RightToLeft,
}

/// Which way a paragraph is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextDirection {
    /// The way its first letter runs; left to right when it has none.
    #[default]
    Automatic,
    LeftToRight,
    RightToLeft,
}

/// Whether a language reads from right to left: as a project's `directions`
/// say, else from its tag.
pub fn right_to_left(directions: &BTreeMap<String, LanguageDirection>, language: &str) -> bool {
    match directions.get(language) {
        Some(LanguageDirection::RightToLeft) => true,
        Some(LanguageDirection::LeftToRight) => false,
        Some(LanguageDirection::Automatic) | None => reads_right_to_left(language),
    }
}

/// Whether a language is written from right to left, from its tag or column
/// name. A script in the tag decides (`az-Arab` is, `ar-Latn` is not), else
/// the language. A name that is not a tag, such as `Arabic`, is left to right.
pub fn reads_right_to_left(language: &str) -> bool {
    let Some(tag) = LanguageTag::parse(language) else {
        return false;
    };
    match tag.script.as_deref() {
        Some(script) => matches!(
            script,
            "Adlm" | "Arab" | "Aran" | "Hebr" | "Mand" | "Nkoo" | "Rohg" | "Samr" | "Syrc" | "Thaa"
        ),
        None => matches!(
            tag.language.as_str(),
            // Arabic, its spoken forms, and other languages in its letters.
            "ar" | "ara" | "arz" | "ary" | "arq" | "apc" | "acm" | "ajp" | "azb" | "bal"
                | "ckb" | "fa" | "fas" | "per" | "glk" | "ks" | "lrc" | "mzn" | "pnb"
                | "prs" | "ps" | "pus" | "rhg" | "sd" | "skr" | "ug" | "ur" | "urd"
                // Hebrew letters, with the old codes.
                | "he" | "heb" | "iw" | "yi" | "ji" | "yid"
                // Syriac, Aramaic, Thaana, N'Ko.
                | "arc" | "syr" | "dv" | "div" | "nqo"
        ),
    }
}

/// Whether a text has a letter or a mark that makes part of it run from
/// right to left. It reads the bytes once and allocates nothing; text in
/// Latin, Greek or Cyrillic letters never decodes a character.
pub fn has_right_to_left(text: &str) -> bool {
    // Every such character from U+0590 on starts with a byte of 0xD6 or
    // more, and no later byte of a character is that high.
    text.bytes()
        .enumerate()
        .any(|(at, byte)| byte >= 0xD6 && text[at..].chars().next().is_some_and(is_right_to_left))
}

/// A value put into a line of mixed text, between the marks that keep its
/// order its own (first strong isolate and pop directional isolate): `-5`
/// stays `-5`, and a Latin name does not pull the words after it along.
pub fn isolated(value: &str) -> String {
    format!("\u{2068}{value}\u{2069}")
}

/// Whether a character belongs to a right-to-left script, or is a mark that
/// starts a right-to-left run.
pub fn is_right_to_left(c: char) -> bool {
    matches!(
        c,
        '\u{0590}'..='\u{08FF}'
            | '\u{200F}'
            | '\u{202B}'
            | '\u{202E}'
            | '\u{2067}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFE}'
            | '\u{10800}'..='\u{10FFF}'
            | '\u{1E800}'..='\u{1EFFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_reads_the_way_its_script_or_tag_says() {
        for language in [
            "ar",
            "ar-EG",
            "AR_sa",
            "he",
            "he-IL",
            "iw",
            "fa",
            "ur-PK",
            "ps",
            "ckb",
            "yi",
            "dv",
            "az-Arab",
            "pa-Arab-PK",
        ] {
            assert!(reads_right_to_left(language), "{language}");
        }
        for language in [
            "en",
            "fr",
            "ja",
            "ru",
            "ar-Latn",
            "tr",
            "az",
            "ku",
            "Arabic",
            "العربية",
            "",
        ] {
            assert!(!reads_right_to_left(language), "{language}");
        }
    }

    #[test]
    fn only_right_to_left_letters_and_marks_are_found() {
        for text in [
            "سلام",
            "Ali: שלום",
            "\u{200f}abc",
            "123 \u{fe8e}",
            "\u{1e900}",
        ] {
            assert!(has_right_to_left(text), "{text:?}");
        }
        for text in [
            "",
            "Play the game 100%",
            "Émigré Ωμέγα Приве́т",
            "日本語 한국어 กขค",
            "👍🏽 \u{200e}\u{feff}\u{2066}1\u{2069}…",
        ] {
            assert!(!has_right_to_left(text), "{text:?}");
        }
    }
}
