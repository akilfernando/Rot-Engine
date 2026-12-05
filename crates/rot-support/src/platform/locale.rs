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

/// Windows is not read yet: a game there starts in the project's default
/// language until a script or the player chooses another.
#[cfg(windows)]
fn read_system_languages() -> Vec<String> {
    Vec::new()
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
