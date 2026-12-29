use super::*;
use crate::localization::plural::PLURAL_LANGUAGES;

fn moment(date: [i64; 3], clock: [i64; 3]) -> Moment {
    Moment::new(date, clock).unwrap()
}

/// Each language's four styles for 2026-12-09 15:05, worked out from the
/// CLDR 49 files by a separate program and compared by eye with a browser
/// engine's `Intl` (CLDR 48).
#[test]
fn every_language_writes_every_style() {
    #[rustfmt::skip]
    let expected = [
        ["ar", "9\u{200f}/12\u{200f}/2026", "9 ديسمبر 2026", "3:05 م", "9\u{200f}/12\u{200f}/2026، 3:05 م"],
        ["cs", "9. 12. 2026", "9. prosince 2026", "15:05", "9. 12. 2026 15:05"],
        ["de", "9.12.2026", "9. Dezember 2026", "15:05", "9.12.2026, 15:05"],
        ["en", "12/9/2026", "December 9, 2026", "3:05\u{a0}PM", "12/9/2026, 3:05\u{a0}PM"],
        ["es", "9/12/2026", "9 de diciembre de 2026", "15:05", "9/12/2026, 15:05"],
        ["fi", "9.12.2026", "9. joulukuuta 2026", "15.05", "9.12.2026 15.05"],
        ["fr", "09/12/2026", "9 décembre 2026", "15:05", "09/12/2026 15:05"],
        ["id", "9/12/2026", "9 Desember 2026", "15.05", "9/12/2026 15.05"],
        ["it", "09/12/2026", "9 dicembre 2026", "15:05", "09/12/2026, 15:05"],
        ["ja", "2026/12/9", "2026年12月9日", "15:05", "2026/12/9 15:05"],
        ["ko", "2026/12/9", "2026년 12월 9일", "오후 3:05", "2026/12/9 오후 3:05"],
        ["nl", "9-12-2026", "9 december 2026", "15:05", "9-12-2026, 15:05"],
        ["pl", "9.12.2026", "9 grudnia 2026", "15:05", "9.12.2026, 15:05"],
        ["pt", "09/12/2026", "9 de dezembro de 2026", "15:05", "09/12/2026 15:05"],
        ["pt-PT", "09/12/2026", "9 de dezembro de 2026", "15:05", "09/12/2026, 15:05"],
        ["ru", "09.12.2026", "9 декабря 2026\u{a0}г.", "15:05", "09.12.2026, 15:05"],
        ["sk", "9. 12. 2026", "9. decembra 2026", "15:05", "9. 12. 2026 15:05"],
        ["sv", "2026-12-09", "9 december 2026", "15:05", "2026-12-09 15:05"],
        ["th", "9/12/2026", "9 ธันวาคม ค.ศ. 2026", "15:05 น.", "9/12/2026 15:05 น."],
        ["tr", "9.12.2026", "9 Aralık 2026", "15:05", "9.12.2026 15:05"],
        ["uk", "09.12.2026", "9 грудня 2026\u{a0}р.", "15:05", "09.12.2026, 15:05"],
        ["vi", "9/12/2026", "9 tháng 12, 2026", "15:05", "15:05 9/12/2026"],
        ["zh", "2026/12/9", "2026年12月9日", "15:05", "2026/12/9 15:05"],
    ];
    let at = moment([2026, 12, 9], [15, 5, 59]);
    for [language, written @ ..] in &expected {
        for (style, written) in DateStyle::ALL.into_iter().zip(written) {
            assert_eq!(write(at, style, language), *written, "{language} {style:?}");
        }
    }
    // The table covers what plural rules and numbers cover.
    for language in PLURAL_LANGUAGES {
        assert!(expected.iter().any(|row| row[0] == *language), "{language}");
        assert!(
            DATE_ROWS.iter().any(|row| row.language == *language),
            "{language}"
        );
    }
    assert_eq!(DATE_ROWS.len(), expected.len());
}

#[test]
fn a_region_uses_its_language_and_an_unknown_one_english() {
    let at = moment([2026, 12, 9], [15, 5, 0]);
    let short = |language| write(at, DateStyle::Short, language);
    assert_eq!(short("de-AT"), "9.12.2026");
    assert_eq!(short("en_GB"), "12/9/2026");
    let both = |language| write(at, DateStyle::DateAndTime, language);
    assert_eq!(both("pt-BR"), both("pt"));
    assert_eq!(both("pt-AO"), both("pt-PT"));
    assert_ne!(both("pt"), both("pt-PT"));
    for language in ["", "xx", "English", "Deutsch"] {
        assert_eq!(short(language), "12/9/2026", "{language}");
    }
}

#[test]
fn midnight_noon_and_both_halves_of_the_day() {
    let time = |hour, language| write(moment([1, 1, 1], [hour, 7, 0]), DateStyle::Time, language);
    for (hour, english, german) in [
        (0, "12:07\u{a0}AM", "00:07"),
        (1, "1:07\u{a0}AM", "01:07"),
        (11, "11:07\u{a0}AM", "11:07"),
        (12, "12:07\u{a0}PM", "12:07"),
        (13, "1:07\u{a0}PM", "13:07"),
        (23, "11:07\u{a0}PM", "23:07"),
    ] {
        assert_eq!(time(hour, "en"), english);
        assert_eq!(time(hour, "de"), german);
    }
    assert_eq!(time(9, "ko"), "오전 9:07");
    assert_eq!(time(9, "ar"), "9:07 ص");
}

/// Every month's name, in every language, is where the long style puts it.
#[test]
fn every_month_has_its_own_name() {
    for row in &DATE_ROWS {
        let names: std::collections::BTreeSet<_> = (1..=12)
            .map(|month| {
                write(
                    moment([2026, month, 3], [0; 3]),
                    DateStyle::Long,
                    row.language,
                )
            })
            .collect();
        assert_eq!(names.len(), 12, "{}", row.language);
        assert!(names
            .iter()
            .all(|name| name.contains("2026") && !name.contains('\'')));
    }
}

#[test]
fn seconds_become_dates_across_leap_days_and_centuries() {
    for (seconds, written) in [
        (0, "1970-01-01 00:00:00"),
        (-1, "1969-12-31 23:59:59"),
        (951_782_400, "2000-02-29 00:00:00"),
        (951_868_800, "2000-03-01 00:00:00"),
        (1_709_251_199, "2024-02-29 23:59:59"),
        (-2_203_891_201, "1900-02-28 23:59:59"),
        (-2_203_891_200, "1900-03-01 00:00:00"),
        (4_107_542_400, "2100-03-01 00:00:00"),
        (*SECONDS.start(), "0001-01-01 00:00:00"),
        (*SECONDS.end(), "9999-12-31 23:59:59"),
    ] {
        let found = Moment::from_seconds(seconds).unwrap();
        assert_eq!(found.to_string(), written, "{seconds}");
    }
    for seconds in [SECONDS.start() - 1, SECONDS.end() + 1, i64::MIN, i64::MAX] {
        assert_eq!(Moment::from_seconds(seconds), None);
    }
}

/// Every day from the year 1 to 9999 follows the one before it.
#[test]
fn every_day_of_every_year_follows_the_last() {
    let mut seconds = *SECONDS.start();
    let mut days = 0;
    for year in 1..=9999 {
        for month in 1..=12 {
            for day in 1..=days_in_month(year, month) {
                let found = Moment::from_seconds(seconds).unwrap();
                assert_eq!(found, moment([year, month, day], [0; 3]));
                seconds += DAY;
                days += 1;
            }
        }
    }
    assert_eq!(seconds, SECONDS.end() + 1);
    assert_eq!(days, 3_652_059);
}

#[test]
fn the_first_and_last_years_are_written_whole() {
    let write = |year, language| write(moment([year, 2, 3], [0; 3]), DateStyle::Short, language);
    assert_eq!(write(1, "en"), "2/3/1");
    assert_eq!(write(1, "sv"), "1-02-03");
    assert_eq!(write(9999, "fr"), "03/02/9999");
}

#[test]
fn parts_out_of_range_are_named() {
    for (date, clock, error) in [
        (
            [0, 1, 1],
            [0; 3],
            "year must be a whole number from 1 to 9999",
        ),
        (
            [10_000, 1, 1],
            [0; 3],
            "year must be a whole number from 1 to 9999",
        ),
        (
            [2026, 13, 1],
            [0; 3],
            "month must be a whole number from 1 to 12",
        ),
        (
            [2026, 2, 29],
            [0; 3],
            "day must be a whole number from 1 to 28",
        ),
        (
            [2024, 2, 30],
            [0; 3],
            "day must be a whole number from 1 to 29",
        ),
        (
            [1900, 2, 29],
            [0; 3],
            "day must be a whole number from 1 to 28",
        ),
        (
            [2026, 4, 31],
            [0; 3],
            "day must be a whole number from 1 to 30",
        ),
        (
            [2026, 1, 1],
            [24, 0, 0],
            "hour must be a whole number from 0 to 23",
        ),
        (
            [2026, 1, 1],
            [0, 60, 0],
            "minute must be a whole number from 0 to 59",
        ),
        (
            [2026, 1, 1],
            [0, 0, 60],
            "second must be a whole number from 0 to 59",
        ),
    ] {
        assert_eq!(Moment::new(date, clock), Err(error.to_owned()));
    }
    assert!(Moment::new([2000, 2, 29], [23, 59, 59]).is_ok());
}
