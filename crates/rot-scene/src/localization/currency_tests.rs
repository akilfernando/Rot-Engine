use super::*;
use crate::localization::plural::PLURAL_LANGUAGES;
use number::Value;

fn money(amount: f64, code: &str, language: &str) -> String {
    write(
        Value::Float(amount),
        CurrencyCode::parse(code).unwrap(),
        language,
    )
}

/// In each language: 1234.5 EUR, -0.5 USD, 1234567 JPY (no decimals), 1.5
/// KWD (three) and 12 of XTS, a code no country uses. Worked out from the
/// CLDR 49 files by a separate program, with [`number`]'s grouping, and
/// compared by eye with a browser engine's `Intl` (CLDR 48).
#[test]
fn every_language_writes_symbols_sides_and_decimals() {
    #[rustfmt::skip]
    let expected = [
        ["ar", "\u{200f}1,234.50\u{a0}€", "\u{200f}-0.50\u{a0}US$", "\u{200f}1,234,567\u{a0}JP¥", "\u{200f}1.500\u{a0}د.ك.\u{200f}", "\u{200f}12.00\u{a0}XTS"],
        ["cs", "1\u{a0}234,50\u{a0}€", "-0,50\u{a0}US$", "1\u{a0}234\u{a0}567\u{a0}JP¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["de", "1.234,50\u{a0}€", "-0,50\u{a0}$", "1.234.567\u{a0}¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["en", "€1,234.50", "-$0.50", "¥1,234,567", "KWD\u{a0}1.500", "XTS\u{a0}12.00"],
        ["es", "1234,50\u{a0}€", "-0,50\u{a0}US$", "1.234.567\u{a0}JPY", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["fi", "1\u{a0}234,50\u{a0}€", "-0,50\u{a0}$", "1\u{a0}234\u{a0}567\u{a0}¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["fr", "1\u{a0}234,50\u{a0}€", "-0,50\u{a0}$US", "1\u{a0}234\u{a0}567\u{a0}JPY", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["id", "€1.234,50", "-US$0,50", "JP¥1.234.567", "KWD\u{a0}1,500", "XTS\u{a0}12,00"],
        ["it", "1.234,50\u{a0}€", "-0,50\u{a0}USD", "1.234.567\u{a0}JPY", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["ja", "€1,234.50", "-$0.50", "￥1,234,567", "KWD\u{a0}1.500", "XTS\u{a0}12.00"],
        ["ko", "€1,234.50", "-US$0.50", "JP¥1,234,567", "KWD\u{a0}1.500", "XTS\u{a0}12.00"],
        ["nl", "€\u{a0}1.234,50", "US$\u{a0}-0,50", "JP¥\u{a0}1.234.567", "KWD\u{a0}1,500", "XTS\u{a0}12,00"],
        ["pl", "1234,50\u{a0}€", "-0,50\u{a0}USD", "1\u{a0}234\u{a0}567\u{a0}JPY", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["pt", "€\u{a0}1.234,50", "-US$\u{a0}0,50", "JP¥\u{a0}1.234.567", "KWD\u{a0}1,500", "XTS\u{a0}12,00"],
        ["pt-PT", "1234,50\u{a0}€", "-0,50\u{a0}US$", "1\u{a0}234\u{a0}567\u{a0}JP¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["ru", "1\u{a0}234,50\u{a0}€", "-0,50\u{a0}$", "1\u{a0}234\u{a0}567\u{a0}¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["sk", "1\u{a0}234,50\u{a0}€", "-0,50\u{a0}USD", "1\u{a0}234\u{a0}567\u{a0}JPY", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["sv", "1\u{a0}234,50\u{a0}€", "-0,50\u{a0}US$", "1\u{a0}234\u{a0}567\u{a0}JPY", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["th", "€1,234.50", "-US$0.50", "¥1,234,567", "KWD\u{a0}1.500", "XTS\u{a0}12.00"],
        ["tr", "€1.234,50", "-$0,50", "¥1.234.567", "KWD\u{a0}1,500", "XTS\u{a0}12,00"],
        ["uk", "1\u{a0}234,50\u{a0}EUR", "-0,50\u{a0}USD", "1\u{a0}234\u{a0}567\u{a0}¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["vi", "1.234,50\u{a0}€", "-0,50\u{a0}US$", "1.234.567\u{a0}¥", "1,500\u{a0}KWD", "12,00\u{a0}XTS"],
        ["zh", "€1,234.50", "-US$0.50", "JP¥1,234,567", "KWD\u{a0}1.500", "XTS\u{a0}12.00"],
    ];
    for [language, written @ ..] in &expected {
        let amounts = [
            (1234.5, "EUR"),
            (-0.5, "USD"),
            (1_234_567.0, "JPY"),
            (1.5, "KWD"),
            (12.0, "XTS"),
        ];
        for ((amount, code), written) in amounts.into_iter().zip(written) {
            assert_eq!(money(amount, code, language), *written, "{language} {code}");
        }
    }
    for language in PLURAL_LANGUAGES {
        assert!(expected.iter().any(|row| row[0] == *language), "{language}");
        assert!(
            MONEY_ROWS.iter().any(|row| row.language == *language),
            "{language}"
        );
    }
    assert_eq!(MONEY_ROWS.len(), expected.len());
}

/// Rounding is half away from zero on the amount's decimal digits, for
/// currencies with 2, 0 and 3 decimals.
#[test]
fn amounts_round_half_away_from_zero() {
    for (amount, code, written) in [
        (1.005, "USD", "$1.01"),
        (2.675, "USD", "$2.68"),
        (0.125, "USD", "$0.13"),
        (-0.125, "USD", "-$0.13"),
        (1.004_999, "USD", "$1.00"),
        (999.995, "USD", "$1,000.00"),
        (-0.004, "USD", "$0.00"),
        (0.5, "JPY", "¥1"),
        (2.5, "JPY", "¥3"),
        (-2.5, "JPY", "-¥3"),
        (1.0005, "KWD", "KWD\u{a0}1.001"),
    ] {
        assert_eq!(money(amount, code, "en"), written, "{amount} {code}");
    }
    // A whole number is written exactly.
    let whole = |amount| {
        write(
            Value::Integer(amount),
            CurrencyCode::parse("USD").unwrap(),
            "en",
        )
    };
    assert_eq!(whole(5), "$5.00");
    assert_eq!(whole(i64::MAX), "$9,223,372,036,854,775,807.00");
}

#[test]
fn a_code_is_three_letters_and_an_unknown_one_is_written_as_itself() {
    for bad in ["", "EU", "EURO", "E1R", "€", "ÉUR"] {
        assert_eq!(CurrencyCode::parse(bad), None, "{bad}");
    }
    assert_eq!(money(1.0, "eur", "en"), "€1.00");
    assert_eq!(money(1.0, "ZZZ", "en"), "ZZZ\u{a0}1.00");
    assert_eq!(money(1.0, "ZZZ", "de"), "1,00\u{a0}ZZZ");
    assert_eq!(money(1.0, "EUR", "English"), "€1.00");
}

#[test]
fn a_symbol_that_ends_in_a_letter_stands_apart() {
    assert_eq!(money(5.0, "IDR", "id"), "Rp\u{a0}5");
    assert_eq!(money(5.0, "XAF", "en"), "FCFA\u{a0}5");
    assert_eq!(money(5.0, "BRL", "en"), "R$5.00");
    assert_eq!(money(5.0, "CNY", "ja"), "元\u{a0}5.00");
}

#[test]
fn the_tables_are_sorted_with_no_repeats() {
    assert!(DIGITS.is_sorted_by(|a, b| a.0 < b.0));
    for row in &MONEY_ROWS {
        assert!(
            row.symbols.is_sorted_by(|a, b| a.0 < b.0),
            "{}",
            row.language
        );
        for pattern in [row.positive, row.negative] {
            assert_eq!(pattern.matches('#').count(), 1);
            assert_eq!(pattern.matches('\u{a4}').count(), 1);
        }
    }
}
