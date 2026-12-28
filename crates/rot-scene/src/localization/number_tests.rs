use super::*;

const NBSP: &str = "\u{a0}";

fn number(value: Value, language: &str) -> String {
    write(value, Style::Number, None, language)
}

fn int(value: i64, language: &str) -> String {
    number(Value::Integer(value), language)
}

fn float(value: f64, language: &str) -> String {
    number(Value::Float(value), language)
}

#[test]
fn grouping_and_decimals_follow_the_language() {
    let nb = |text: &str| text.replace(' ', NBSP);
    for (language, grouped, decimal, small) in [
        ("en", "1,234,567", "1,234.5", "1,234"),
        ("en-GB", "1,234,567", "1,234.5", "1,234"),
        ("fr", &nb("1 234 567"), &nb("1 234,5"), &nb("1 234")),
        ("de", "1.234.567", "1.234,5", "1.234"),
        ("de-AT", "1.234.567", "1.234,5", "1.234"),
        // Spanish and Polish write a four-digit number whole.
        ("es", "1.234.567", "1234,5", "1234"),
        ("pl", &nb("1 234 567"), "1234,5", "1234"),
        ("pt-BR", "1.234.567", "1.234,5", "1.234"),
        ("pt-PT", &nb("1 234 567"), "1234,5", "1234"),
        ("it", "1.234.567", "1.234,5", "1.234"),
        ("nl", "1.234.567", "1.234,5", "1.234"),
        ("ru", &nb("1 234 567"), &nb("1 234,5"), &nb("1 234")),
        ("tr", "1.234.567", "1.234,5", "1.234"),
        ("ja", "1,234,567", "1,234.5", "1,234"),
        ("ar", "1,234,567", "1,234.5", "1,234"),
        // Not a tag, or a language with no row: English.
        ("English", "1,234,567", "1,234.5", "1,234"),
        ("xx", "1,234,567", "1,234.5", "1,234"),
        ("", "1,234,567", "1,234.5", "1,234"),
    ] {
        assert_eq!(int(1_234_567, language), grouped, "{language}");
        assert_eq!(float(1234.5, language), decimal, "{language}");
        assert_eq!(int(1234, language), small, "{language}");
        assert_eq!(int(12_345, language).chars().count(), 6, "{language}");
        assert_eq!(int(999, language), "999", "{language}");
    }
    // Every language plural rules cover has a row and groups a million.
    for language in super::super::plural::PLURAL_LANGUAGES {
        assert_eq!(int(1_000_000, language).chars().count(), 9, "{language}");
    }
}

#[test]
fn rounding_is_half_away_from_zero_on_the_shortest_digits() {
    let fixed =
        |value: f64, decimals: u8| write(Value::Float(value), Style::Number, Some(decimals), "en");
    assert_eq!(fixed(0.125, 2), "0.13");
    assert_eq!(fixed(0.375, 2), "0.38");
    assert_eq!(fixed(2.5, 0), "3");
    assert_eq!(fixed(3.5, 0), "4");
    assert_eq!(fixed(-2.5, 0), "-3");
    assert_eq!(fixed(1.005, 2), "1.01");
    assert_eq!(fixed(0.0005, 3), "0.001");
    assert_eq!(fixed(0.00049, 3), "0.000");
    assert_eq!(fixed(9.9995, 3), "10.000");
    assert_eq!(fixed(999.5, 0), "1,000");
    assert_eq!(fixed(1.5, 3), "1.500");
    assert_eq!(
        fixed(2.0, MAX_DECIMALS + 5).len(),
        2 + usize::from(MAX_DECIMALS)
    );
    // Up to 3 fraction digits, trailing zeros dropped.
    assert_eq!(float(1.23456, "en"), "1.235");
    assert_eq!(float(1.2004, "en"), "1.2");
    assert_eq!(float(2.0, "en"), "2");
    assert_eq!(float(0.1 + 0.2, "en"), "0.3");
}

#[test]
fn signs_and_edges() {
    assert_eq!(int(-1_234_567, "en"), "-1,234,567");
    assert_eq!(float(-1234.5, "de"), "-1.234,5");
    assert_eq!(int(i64::MIN, "en"), "-9,223,372,036,854,775,808");
    assert_eq!(
        int(i64::MAX, "fr").replace(NBSP, " "),
        "9 223 372 036 854 775 807"
    );
    assert_eq!(int(0, "en"), "0");
    assert_eq!(float(-0.0, "en"), "0");
    assert_eq!(float(-0.0001, "en"), "0");
    assert_eq!(float(f64::NAN, "en"), "NaN");
    assert_eq!(float(f64::INFINITY, "fr"), "∞");
    assert_eq!(float(f64::NEG_INFINITY, "en"), "-∞");
    // Beyond 2^53 a float prints its shortest digits padded with zeros.
    assert_eq!(
        float(9_007_199_254_740_993.0, "en"),
        "9,007,199,254,740,992"
    );
    assert_eq!(float(1e21, "en"), "1,000,000,000,000,000,000,000");
    assert_eq!(float(f64::MAX, "en").len(), 309 + 102);
    assert_eq!(float(5e-324, "en"), "0");
    assert_eq!(float(123_456.0, "en"), "123,456");
}

#[test]
fn percent_moves_the_point_and_places_the_sign() {
    let percent =
        |value: f64, language: &str| write(Value::Float(value), Style::Percent, None, language);
    assert_eq!(percent(0.45, "en"), "45%");
    assert_eq!(percent(0.456, "en"), "46%");
    assert_eq!(percent(0.455, "en"), "46%");
    assert_eq!(percent(0.45, "fr"), format!("45{NBSP}%"));
    assert_eq!(percent(0.45, "de"), format!("45{NBSP}%"));
    assert_eq!(percent(0.45, "tr"), "%45");
    assert_eq!(percent(-0.05, "tr"), "-%5");
    assert_eq!(percent(12.5, "en"), "1,250%");
    assert_eq!(percent(0.0, "en"), "0%");
    assert_eq!(
        write(Value::Float(0.12345), Style::Percent, Some(1), "en"),
        "12.3%"
    );
    assert_eq!(
        write(Value::Integer(3), Style::Percent, None, "es"),
        format!("300{NBSP}%")
    );
}

#[test]
fn durations_count_whole_seconds() {
    let duration = |value: Value| write(value, Style::Duration, None, "fr");
    assert_eq!(duration(Value::Integer(0)), "0:00");
    assert_eq!(duration(Value::Integer(65)), "1:05");
    assert_eq!(duration(Value::Float(65.9)), "1:05");
    assert_eq!(duration(Value::Integer(3599)), "59:59");
    assert_eq!(duration(Value::Integer(3600)), "1:00:00");
    assert_eq!(duration(Value::Integer(7_325)), "2:02:05");
    assert_eq!(duration(Value::Integer(-65)), "-1:05");
    assert_eq!(duration(Value::Float(-0.5)), "0:00");
    assert_eq!(duration(Value::Float(f64::NAN)), "NaN");
    assert!(duration(Value::Integer(i64::MIN)).starts_with("-2562047788015215:"));
}

#[test]
fn style_names_round_trip() {
    for style in [Style::Number, Style::Percent, Style::Duration] {
        assert_eq!(Style::parse(style.name()), Some(style));
    }
    assert_eq!(Style::parse("plural"), None);
}
