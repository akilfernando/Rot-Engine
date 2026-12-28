//! Numbers written for a language: grouping and decimal marks from a small
//! hand-written table for the languages [`super::plural`] covers, the
//! percent sign's place, and durations such as `1:05`. Output never depends
//! on the machine: a value is turned into decimal digits once (an integer
//! exactly, a float through its shortest round-trip form, which Rust writes
//! the same on every platform) and everything after that is digit arithmetic.
//!
//! - Rounding is half away from zero on those digits: 0.125 to two places is
//!   0.13, 2.5 to none is 3, -2.5 is -3, and 1.005 is 1.01.
//! - [`Style::Number`] shows at most 3 fraction digits and [`Style::Percent`]
//!   none, with trailing zeros dropped; a fixed count of 0 to
//!   [`MAX_DECIMALS`] keeps them.
//! - A float beyond 2^53 prints the digits of its shortest form padded with
//!   zeros, such as 1e21 as 1,000,000,000,000,000,000,000. An integer prints
//!   exactly.
//! - NaN prints `NaN` and infinities `∞` and `-∞`. Negative zero, and a
//!   negative value that rounds to zero, print without a sign.
//! - The minus sign is `-` in every language.
use super::LanguageTag;

/// The most fraction digits a fixed count can ask for.
pub const MAX_DECIMALS: u8 = 9;

/// How a value is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Grouped, up to 3 fraction digits: `1,234.5`.
    Number,
    /// Times 100 with the language's percent sign, no fraction: `45%`.
    Percent,
    /// Seconds as `m:ss`, or `h:mm:ss` from an hour, counted down to the
    /// whole second toward zero: 65.9 is `1:05`.
    Duration,
}

impl Style {
    pub fn name(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Percent => "percent",
            Self::Duration => "duration",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "number" => Self::Number,
            "percent" => Self::Percent,
            "duration" => Self::Duration,
            _ => return None,
        })
    }
}

/// The value to write.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Integer(i64),
    Float(f64),
}

const NO_BREAK_SPACE: &str = "\u{a0}";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PercentSign {
    After,
    /// After a no-break space: `45 %`.
    AfterSpace,
    Before,
}

/// A language's marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Marks {
    group: &'static str,
    decimal: char,
    /// Grouping starts at this many digits: 4 for most languages, 5 where
    /// a four-digit number is written whole (`1234`, then `12.345`).
    grouping_from: usize,
    percent: PercentSign,
}

const ENGLISH: Marks = Marks {
    group: ",",
    decimal: '.',
    grouping_from: 4,
    percent: PercentSign::After,
};

/// The marks for a language tag or column name. A name that is not a tag,
/// and a language not in the table, use English. Where a language groups
/// with a narrow no-break space (U+202F), a no-break space (U+00A0) is used,
/// since the built-in font draws only that one. Arabic uses Western digits
/// with its Latin-digit marks for the same reason.
fn marks(language: &str) -> Marks {
    use PercentSign::*;
    let Some(tag) = LanguageTag::parse(language) else {
        return ENGLISH;
    };
    let marks = |group, decimal, grouping_from, percent| Marks {
        group,
        decimal,
        grouping_from,
        percent,
    };
    let space = NO_BREAK_SPACE;
    match tag.language.as_str() {
        "de" => marks(".", ',', 4, AfterSpace),
        "es" => marks(".", ',', 5, AfterSpace),
        "it" | "nl" | "id" | "vi" => marks(".", ',', 4, After),
        "pt" if super::plural::portuguese_like_portugal(tag.region.as_deref()) => {
            marks(space, ',', 5, After)
        }
        "pt" => marks(".", ',', 4, After),
        "tr" => marks(".", ',', 4, Before),
        "fr" | "sv" | "fi" | "ru" | "cs" | "sk" => marks(space, ',', 4, AfterSpace),
        "uk" => marks(space, ',', 4, After),
        "pl" => marks(space, ',', 5, After),
        _ => ENGLISH,
    }
}

/// Decimal digits of a value's size and where its point goes: the value is
/// `0.d1d2d3… × 10^point`.
struct Digits {
    negative: bool,
    digits: Vec<u8>,
    point: i64,
}

impl Digits {
    fn of(value: Value) -> Self {
        match value {
            Value::Integer(value) => {
                let digits: Vec<u8> = value
                    .unsigned_abs()
                    .to_string()
                    .bytes()
                    .map(|b| b - b'0')
                    .collect();
                Self {
                    negative: value < 0,
                    point: digits.len() as i64,
                    digits,
                }
            }
            Value::Float(value) => {
                // `{:e}` is the shortest form that reads back as the same
                // float, such as `1.005e0` or `5e-324`, on every platform.
                let written = format!("{:e}", value.abs());
                let (mantissa, exponent) = written.split_once('e').unwrap_or((&written, "0"));
                let exponent: i64 = exponent.parse().unwrap_or(0);
                let digits = mantissa
                    .bytes()
                    .filter(u8::is_ascii_digit)
                    .map(|b| b - b'0')
                    .collect();
                Self {
                    negative: value.is_sign_negative(),
                    digits,
                    point: exponent + 1,
                }
            }
        }
    }

    /// Keep `decimals` fraction digits, rounding half away from zero.
    fn round(&mut self, decimals: u8) {
        let keep = self.point + i64::from(decimals);
        if keep < 0 {
            self.digits.clear();
            return;
        }
        let keep = keep as usize;
        if keep >= self.digits.len() {
            return;
        }
        let up = self.digits[keep] >= 5;
        self.digits.truncate(keep);
        if up {
            let mut index = keep;
            loop {
                if index == 0 {
                    self.digits.insert(0, 1);
                    self.point += 1;
                    break;
                }
                index -= 1;
                if self.digits[index] == 9 {
                    self.digits[index] = 0;
                } else {
                    self.digits[index] += 1;
                    break;
                }
            }
        }
    }

    /// The whole part's digits and the fraction's, `decimals` long when
    /// fixed, else with trailing zeros dropped.
    fn split(&self, decimals: u8, fixed: bool) -> (String, String) {
        let digit = |index: i64| {
            usize::try_from(index)
                .ok()
                .and_then(|index| self.digits.get(index))
                .map_or('0', |d| char::from(b'0' + d))
        };
        let whole: String = (0..self.point).map(digit).collect();
        // Zero, which percent can shift, has no leading zeros.
        let whole = match whole.trim_start_matches('0') {
            "" => "0".to_owned(),
            trimmed => trimmed.to_owned(),
        };
        let mut fraction: String = (0..i64::from(decimals))
            .map(|index| digit(self.point + index))
            .collect();
        if !fixed {
            fraction.truncate(fraction.trim_end_matches('0').len());
        }
        (whole, fraction)
    }

    fn is_zero(&self) -> bool {
        self.digits.iter().all(|d| *d == 0)
    }
}

fn grouped(out: &mut String, whole: &str, marks: Marks) {
    if whole.len() < marks.grouping_from {
        out.push_str(whole);
        return;
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push_str(marks.group);
        }
        out.push(digit);
    }
}

/// A value written in a style for a language. `decimals` fixes the fraction
/// digits of a number or percent (at most [`MAX_DECIMALS`]); `None` shows up
/// to 3 for a number and none for a percent. A duration ignores it.
pub fn write(value: Value, style: Style, decimals: Option<u8>, language: &str) -> String {
    if let Value::Float(float) = value {
        if float.is_nan() {
            return "NaN".into();
        }
        if float.is_infinite() {
            return if float < 0.0 { "-∞" } else { "∞" }.into();
        }
    }
    let marks = marks(language);
    if style == Style::Duration {
        return duration(value);
    }
    let mut digits = Digits::of(value);
    if style == Style::Percent {
        digits.point += 2;
    }
    let fixed = decimals.is_some();
    let decimals = decimals
        .unwrap_or(if style == Style::Number { 3 } else { 0 })
        .min(MAX_DECIMALS);
    digits.round(decimals);
    let (whole, fraction) = digits.split(decimals, fixed);
    let mut out = String::new();
    if digits.negative && !digits.is_zero() {
        out.push('-');
    }
    if style == Style::Percent && marks.percent == PercentSign::Before {
        out.push('%');
    }
    grouped(&mut out, &whole, marks);
    if !fraction.is_empty() {
        out.push(marks.decimal);
        out.push_str(&fraction);
    }
    if style == Style::Percent {
        match marks.percent {
            PercentSign::After => out.push('%'),
            PercentSign::AfterSpace => {
                out.push_str(NO_BREAK_SPACE);
                out.push('%');
            }
            PercentSign::Before => {}
        }
    }
    out
}

/// Whole seconds toward zero, as `m:ss` or `h:mm:ss`.
fn duration(value: Value) -> String {
    let seconds = match value {
        Value::Integer(seconds) => seconds,
        // `as` truncates toward zero and saturates at the i64 range.
        Value::Float(seconds) => seconds as i64,
    };
    let sign = if seconds < 0 { "-" } else { "" };
    let total = seconds.unsigned_abs();
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{sign}{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{sign}{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
#[path = "number_tests.rs"]
mod tests;
