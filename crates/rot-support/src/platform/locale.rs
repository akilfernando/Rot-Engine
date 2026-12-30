//! The languages the player's system asks for, most preferred first.
//!
//! Read once per process. Games use the answer only to pick the language a
//! fresh run starts in; it never reaches a replay or a Play Check.
use std::sync::{Arc, OnceLock};

/// At most this many languages are kept from the system's list.
pub const MAX_SYSTEM_LANGUAGES: usize = 16;
const MAX_LANGUAGE_BYTES: usize = 64;

/// The system's preferred languages as it reported them, such as `pt_BR` or
/// `fr-CA`, most preferred first. The first call reads them; later calls
/// return the same list.
pub fn system_languages() -> Arc<[String]> {
    static LANGUAGES: OnceLock<Arc<[String]>> = OnceLock::new();
    LANGUAGES
        .get_or_init(|| read_system_languages().into())
        .clone()
}

#[cfg(not(windows))]
fn read_system_languages() -> Vec<String> {
    languages_from_environment(|name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;
#[cfg(windows)]
use windows::read_system_languages;

/// Decode Windows' ordered, double-NUL-terminated list of display languages.
/// Require both terminators, skip oversized names and stop after 16 distinct
/// choices. The game's string table handles language and region matching.
pub fn languages_from_windows(buffer: &[u16]) -> Vec<String> {
    let Some(list) = buffer.strip_suffix(&[0, 0]) else {
        return Vec::new();
    };
    let mut languages = Vec::new();
    for units in list.split(|&unit| unit == 0) {
        if units.is_empty() {
            return Vec::new();
        }
        if units.len() > MAX_LANGUAGE_BYTES {
            continue;
        }
        let Ok(tag) = String::from_utf16(units) else {
            return Vec::new();
        };
        if tag.len() <= MAX_LANGUAGE_BYTES && !languages.contains(&tag) {
            languages.push(tag);
            if languages.len() == MAX_SYSTEM_LANGUAGES {
                break;
            }
        }
    }
    languages
}

/// The POSIX and GNU rule for message languages. The locale is the first
/// set of `LC_ALL`, `LC_MESSAGES` and `LANG`. When it is unset, `C` or
/// `POSIX` there is no language. Otherwise the colon-separated `LANGUAGE`
/// list comes first, then the locale. An encoding (`.UTF-8`) and a modifier
/// (`@euro`) are removed; `C` and `POSIX` entries and repeats are skipped.
pub fn languages_from_environment(read: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|name| read(name).filter(|value| !value.is_empty()));
    let Some(locale) = locale.filter(|locale| !is_posix(&strip(locale))) else {
        return Vec::new();
    };
    let mut languages: Vec<String> = Vec::new();
    let list = read("LANGUAGE").unwrap_or_default();
    for entry in list.split(':').chain(std::iter::once(locale.as_str())) {
        let entry = strip(entry);
        if entry.is_empty()
            || entry.len() > MAX_LANGUAGE_BYTES
            || is_posix(&entry)
            || languages.contains(&entry)
        {
            continue;
        }
        if languages.len() == MAX_SYSTEM_LANGUAGES {
            break;
        }
        languages.push(entry);
    }
    languages
}

fn strip(entry: &str) -> String {
    let end = entry.find(['.', '@']).unwrap_or(entry.len());
    entry[..end].trim().to_owned()
}

fn is_posix(entry: &str) -> bool {
    entry == "C" || entry == "POSIX"
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn read(pairs: &[(&str, &str)]) -> Vec<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        languages_from_environment(|name| map.get(name).cloned())
    }

    fn windows_list(text: &str) -> Vec<String> {
        languages_from_windows(&text.encode_utf16().collect::<Vec<_>>())
    }

    #[test]
    fn windows_language_names_keep_preference_order_and_scripts() {
        assert_eq!(windows_list("fr-CA\0\0"), ["fr-CA"]);
        assert_eq!(
            windows_list("zh-Hant-TW\0fr-CA\0fr-CA\0en-US\0\0"),
            ["zh-Hant-TW", "fr-CA", "en-US"]
        );
    }

    #[test]
    fn windows_empty_or_incomplete_lists_give_no_preference() {
        for list in ["", "\0\0", "fr", "fr\0", "fr\0en\0", "fr\0\0en\0\0"] {
            assert!(windows_list(list).is_empty(), "{list:?}");
        }
        assert!(languages_from_windows(&[0xd800, 0, 0]).is_empty());
    }

    #[test]
    fn windows_languages_limit_tag_bytes_and_number_of_choices() {
        let long = "x".repeat(MAX_LANGUAGE_BYTES + 1);
        let wide = "é".repeat(MAX_LANGUAGE_BYTES / 2 + 1);
        assert_eq!(
            windows_list(&format!("{long}\0{wide}\0de-DE\0\0")),
            ["de-DE"]
        );
        let tags: Vec<_> = (0..20).map(|i| format!("es-{i:03}")).collect();
        assert_eq!(
            windows_list(&format!("{}\0\0", tags.join("\0"))),
            tags[..MAX_SYSTEM_LANGUAGES]
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_user_preferred_ui_languages_returns_a_display_tag() {
        let languages = system_languages();
        assert!((1..=MAX_SYSTEM_LANGUAGES).contains(&languages.len()));
        let first = &languages[0];
        let mut parts = first.split('-');
        let language = parts.next().unwrap();
        assert!(
            (2..=3).contains(&language.len()) && language.bytes().all(|b| b.is_ascii_alphabetic()),
            "{first}"
        );
        assert!(
            parts.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric())),
            "{first}"
        );
        assert!(Arc::ptr_eq(&languages, &system_languages()));
    }

    #[test]
    fn language_list_comes_before_the_locale_and_encodings_are_removed() {
        assert_eq!(
            read(&[("LANG", "pt_BR.UTF-8"), ("LANGUAGE", "fr_CA:fr:en")]),
            ["fr_CA", "fr", "en", "pt_BR"]
        );
        assert_eq!(read(&[("LANG", "de_DE.UTF-8@euro")]), ["de_DE"]);
    }

    #[test]
    fn lc_all_beats_lc_messages_beats_lang() {
        let all = [
            ("LC_ALL", "ja_JP.UTF-8"),
            ("LC_MESSAGES", "ko_KR.UTF-8"),
            ("LANG", "en_US.UTF-8"),
        ];
        assert_eq!(read(&all), ["ja_JP"]);
        assert_eq!(read(&all[1..]), ["ko_KR"]);
        assert_eq!(read(&[("LC_ALL", ""), ("LANG", "en_US")]), ["en_US"]);
    }

    #[test]
    fn c_locale_or_no_locale_ignores_the_language_list() {
        assert!(read(&[]).is_empty());
        assert!(read(&[("LANGUAGE", "fr")]).is_empty());
        assert!(read(&[("LANG", "C.UTF-8"), ("LANGUAGE", "fr")]).is_empty());
        assert!(read(&[("LC_ALL", "POSIX"), ("LANG", "fr_FR")]).is_empty());
        assert_eq!(
            read(&[("LANG", "en_GB"), ("LANGUAGE", "C:::en_GB:fr")]),
            ["en_GB", "fr"]
        );
    }

    #[test]
    fn the_list_is_bounded() {
        let long = (0..40)
            .map(|n| format!("x{n}"))
            .collect::<Vec<_>>()
            .join(":");
        let languages = read(&[("LANG", "en"), ("LANGUAGE", &long)]);
        assert_eq!(languages.len(), MAX_SYSTEM_LANGUAGES);
        let huge = "y".repeat(MAX_LANGUAGE_BYTES + 1);
        assert_eq!(read(&[("LANG", "en"), ("LANGUAGE", &huge)]), ["en"]);
    }
}
