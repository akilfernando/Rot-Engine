//! Plural categories for whole numbers, written in code for the languages in
//! [`PLURAL_LANGUAGES`] from the CLDR 49 cardinal rules. A language not in the
//! list uses `other` for every number.
use super::LanguageTag;

/// The CLDR plural categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PluralCategory {
    Zero,
    One,
    Two,
    Few,
    Many,
    Other,
}

impl PluralCategory {
    pub fn name(self) -> &'static str {
        match self {
            Self::Zero => "zero",
            Self::One => "one",
            Self::Two => "two",
            Self::Few => "few",
            Self::Many => "many",
            Self::Other => "other",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "zero" => Self::Zero,
            "one" => Self::One,
            "two" => Self::Two,
            "few" => Self::Few,
            "many" => Self::Many,
            "other" => Self::Other,
            _ => return None,
        })
    }
}

/// The languages with plural rules, by language code. Brazilian and European
/// Portuguese differ. Some locales inherit the `pt-PT` rule.
pub const PLURAL_LANGUAGES: &[&str] = &[
    "ar", "cs", "de", "en", "es", "fi", "fr", "id", "it", "ja", "ko", "nl", "pl", "pt", "ru", "sk",
    "sv", "th", "tr", "uk", "vi", "zh",
];

/// The category of a whole number in a language, given as a tag or a column
/// name. Negative numbers use their size, as CLDR does.
pub fn category(language: &str, number: i64) -> PluralCategory {
    use PluralCategory::*;
    let Some(tag) = LanguageTag::parse(language) else {
        return Other;
    };
    let i = number.unsigned_abs();
    let (i10, i100) = (i % 10, i % 100);
    let million = i != 0 && i.is_multiple_of(1_000_000);
    match tag.language.as_str() {
        // one: i = 1 and v = 0.
        "en" | "de" | "nl" | "sv" | "fi" => {
            if i == 1 {
                One
            } else {
                Other
            }
        }
        // one: n = 1.
        "tr" => {
            if i == 1 {
                One
            } else {
                Other
            }
        }
        // one: i = 0,1; many: a non-zero multiple of a million.
        "fr" => match i {
            0 | 1 => One,
            _ if million => Many,
            _ => Other,
        },
        "pt" => match i {
            1 => One,
            // CLDR 49 parentLocales resolves these regions through pt-PT.
            0 if !matches!(
                tag.region.as_deref(),
                Some(
                    "PT" | "AO"
                        | "CH"
                        | "CV"
                        | "FR"
                        | "GQ"
                        | "GW"
                        | "LU"
                        | "MO"
                        | "MZ"
                        | "ST"
                        | "TL"
                )
            ) =>
            {
                One
            }
            _ if million => Many,
            _ => Other,
        },
        // one: i = 0 or n = 1.
        "vi" => match i {
            0 | 1 => One,
            _ => Other,
        },
        // one: n = 1 (es) or i = 1 and v = 0 (it); many: a million.
        "es" | "it" => match i {
            1 => One,
            _ if million => Many,
            _ => Other,
        },
        // one: i % 10 = 1 and i % 100 != 11; few: i % 10 = 2..4 and
        // i % 100 != 12..14; many: the other whole numbers.
        "ru" | "uk" => {
            if i10 == 1 && i100 != 11 {
                One
            } else if (2..=4).contains(&i10) && !(12..=14).contains(&i100) {
                Few
            } else {
                Many
            }
        }
        // one: i = 1; few: i % 10 = 2..4 and i % 100 != 12..14; many: the
        // other whole numbers.
        "pl" => {
            if i == 1 {
                One
            } else if (2..=4).contains(&i10) && !(12..=14).contains(&i100) {
                Few
            } else {
                Many
            }
        }
        // one: i = 1; few: i = 2..4; many is for fractions only.
        "cs" | "sk" => match i {
            1 => One,
            2..=4 => Few,
            _ => Other,
        },
        // zero: 0; one: 1; two: 2; few: n % 100 = 3..10; many: 11..99.
        "ar" => match (i, i100) {
            (0, _) => Zero,
            (1, _) => One,
            (2, _) => Two,
            (_, 3..=10) => Few,
            (_, 11..=99) => Many,
            _ => Other,
        },
        // Every number is other.
        "ja" | "zh" | "ko" | "id" | "th" => Other,
        _ => Other,
    }
}

#[cfg(test)]
mod tests {
    use super::PluralCategory::*;
    use super::*;

    /// Each covered language at its boundary numbers, against the CLDR
    /// cardinal categories for whole numbers.
    #[test]
    fn plural_categories_at_boundary_numbers() {
        let table: &[(&str, &[(i64, PluralCategory)])] = &[
            (
                "en",
                &[
                    (0, Other),
                    (1, One),
                    (2, Other),
                    (11, Other),
                    (21, Other),
                    (-1, One),
                ],
            ),
            ("de", &[(0, Other), (1, One), (2, Other), (101, Other)]),
            ("nl", &[(0, Other), (1, One), (2, Other)]),
            ("sv", &[(0, Other), (1, One), (2, Other)]),
            ("fi", &[(0, Other), (1, One), (2, Other)]),
            ("tr", &[(0, Other), (1, One), (2, Other), (21, Other)]),
            (
                "fr",
                &[
                    (0, One),
                    (1, One),
                    (2, Other),
                    (999_999, Other),
                    (1_000_000, Many),
                    (1_000_001, Other),
                    (2_000_000, Many),
                ],
            ),
            (
                "pt",
                &[
                    (0, One),
                    (1, One),
                    (2, Other),
                    (1_000_000, Many),
                    (1_000_002, Other),
                ],
            ),
            ("pt-BR", &[(0, One), (1, One), (2, Other)]),
            (
                "pt_PT",
                &[(0, Other), (1, One), (2, Other), (1_000_000, Many)],
            ),
            (
                "es",
                &[
                    (0, Other),
                    (1, One),
                    (2, Other),
                    (1_000_000, Many),
                    (1_000_001, Other),
                ],
            ),
            ("it", &[(0, Other), (1, One), (2, Other), (3_000_000, Many)]),
            (
                "ru",
                &[
                    (0, Many),
                    (1, One),
                    (2, Few),
                    (4, Few),
                    (5, Many),
                    (11, Many),
                    (12, Many),
                    (14, Many),
                    (20, Many),
                    (21, One),
                    (22, Few),
                    (25, Many),
                    (101, One),
                    (111, Many),
                    (112, Many),
                    (122, Few),
                ],
            ),
            (
                "uk",
                &[
                    (0, Many),
                    (1, One),
                    (3, Few),
                    (11, Many),
                    (21, One),
                    (24, Few),
                    (113, Many),
                ],
            ),
            (
                "pl",
                &[
                    (0, Many),
                    (1, One),
                    (2, Few),
                    (4, Few),
                    (5, Many),
                    (12, Many),
                    (14, Many),
                    (21, Many),
                    (22, Few),
                    (101, Many),
                    (102, Few),
                    (112, Many),
                ],
            ),
            (
                "cs",
                &[
                    (0, Other),
                    (1, One),
                    (2, Few),
                    (4, Few),
                    (5, Other),
                    (21, Other),
                ],
            ),
            ("sk", &[(0, Other), (1, One), (3, Few), (5, Other)]),
            (
                "ar",
                &[
                    (0, Zero),
                    (1, One),
                    (2, Two),
                    (3, Few),
                    (10, Few),
                    (11, Many),
                    (99, Many),
                    (100, Other),
                    (101, Other),
                    (102, Other),
                    (103, Few),
                    (111, Many),
                    (1000, Other),
                ],
            ),
            ("ja", &[(0, Other), (1, Other), (2, Other)]),
            ("zh", &[(0, Other), (1, Other), (2, Other)]),
            ("zh-Hans", &[(1, Other)]),
            ("ko", &[(0, Other), (1, Other), (2, Other)]),
            ("id", &[(1, Other)]),
            ("th", &[(1, Other)]),
            ("vi", &[(0, One), (1, One), (-1, One), (2, Other)]),
            ("vi-VN", &[(0, One), (1_000_000, Other)]),
            // Not in the list, or not a tag: other.
            ("xx", &[(0, Other), (1, Other)]),
            ("English", &[(1, Other)]),
        ];
        for (language, cases) in table {
            for (number, expected) in *cases {
                assert_eq!(
                    category(language, *number),
                    *expected,
                    "{language} {number}"
                );
            }
        }
        for language in PLURAL_LANGUAGES {
            assert!(
                table.iter().any(|(name, _)| name == language),
                "{language} has no boundary cases"
            );
        }
        assert_eq!(category("en", i64::MIN), Other);
    }

    #[test]
    fn portuguese_locales_with_the_pt_pt_parent_use_its_cardinal_rule() {
        for language in [
            "pt-AO", "pt-CH", "pt-CV", "pt-FR", "pt-GQ", "pt-GW", "pt-LU", "pt-MO", "pt-MZ",
            "pt-ST", "pt-TL",
        ] {
            for (number, expected) in [(0, Other), (1, One), (1_000_000, Many)] {
                assert_eq!(category(language, number), expected, "{language} {number}");
            }
        }
        assert_eq!(category("PT_latn_ao.UTF-8", 0), Other);
    }

    #[test]
    fn category_names_round_trip() {
        for category in [Zero, One, Two, Few, Many, Other] {
            assert_eq!(PluralCategory::parse(category.name()), Some(category));
        }
        assert_eq!(PluralCategory::parse("plenty"), None);
    }
}
