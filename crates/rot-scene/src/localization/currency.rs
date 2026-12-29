//! Amounts of money written for a language, from the rows in
//! [`super::currency_table`]: the symbol, its side and space, and the
//! currency's decimals. Grouping, the decimal mark and rounding are
//! [`super::number`]'s: an amount becomes decimal digits once and is rounded
//! half away from zero on those digits, so 1.005 is 1.01 and -0.125 is
//! -0.13. Nothing is added or multiplied here; games should keep money in
//! whole units, such as cents, and divide only to show it.
use super::currency_table::{MoneyRow, DIGITS, MONEY_ROWS};
use super::{date::row_name, number, LanguageTag};

/// The decimals of a currency the table does not list.
const DEFAULT_DIGITS: u8 = 2;

/// Three ASCII letters, such as `EUR`, in capitals. A code need not be in
/// the table: one that is not is written as itself, with 2 decimals.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CurrencyCode([u8; 3]);

impl CurrencyCode {
    pub fn parse(code: &str) -> Option<Self> {
        let code: [u8; 3] = code.as_bytes().try_into().ok()?;
        code.iter()
            .all(u8::is_ascii_alphabetic)
            .then(|| Self(code.map(|letter| letter.to_ascii_uppercase())))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("ASCII letters")
    }

    fn digits(self) -> u8 {
        DIGITS
            .iter()
            .find(|(code, _)| *code == self.as_str())
            .map_or(DEFAULT_DIGITS, |(_, digits)| *digits)
    }
}

fn row(language: &str) -> &'static MoneyRow {
    let find = |name: &str| MONEY_ROWS.iter().find(|row| row.language == name);
    LanguageTag::parse(language)
        .and_then(|tag| find(row_name(&tag)))
        .or_else(|| find("en"))
        .expect("the table has English")
}

/// An amount in the currency's main unit, such as 12.5 for $12.50.
pub fn write(amount: number::Value, code: CurrencyCode, language: &str) -> String {
    let row = row(language);
    let amount = number::write(amount, number::Style::Number, Some(code.digits()), language);
    let (pattern, amount) = match amount.strip_prefix('-') {
        Some(size) => (row.negative, size),
        None => (row.positive, amount.as_str()),
    };
    let symbol = row
        .symbols
        .iter()
        .find(|(listed, _)| *listed == code.as_str())
        .map_or(code.as_str(), |(_, symbol)| symbol);
    // CLDR's currencySpacing: letters do not touch the digits, as in
    // `CHF 5`, and a sign such as `$` does.
    let gap = symbol
        .chars()
        .next_back()
        .is_some_and(|last| last.is_alphabetic() || last == '.');
    let mut out = String::new();
    for part in pattern.chars() {
        match part {
            '\u{a4}' => {
                out.push_str(symbol);
                if gap && pattern.contains("\u{a4}#") {
                    out.push('\u{a0}');
                }
            }
            '#' => out.push_str(amount),
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
#[path = "currency_tests.rs"]
mod tests;
