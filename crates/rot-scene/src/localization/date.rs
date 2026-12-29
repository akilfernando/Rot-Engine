//! Dates and times written for a language, from the rows in
//! [`super::date_table`]. A [`Moment`] is a calendar date and a time of day
//! in no particular zone: whoever makes one from seconds has already added
//! the zone's offset. The calendar is the Gregorian one for every year from
//! 1 to 9999, also before 1582. Output never depends on the machine.
//!
//! A language not in the table, and a name that is not a tag, use the
//! English row. A region has no row of its own, except Portugal's and the
//! regions that follow it: `en-GB` is written as `en`.
use super::date_table::{DateRow, DATE_ROWS};
use super::LanguageTag;

/// The first second of the year 1 and the last of 9999.
pub const SECONDS: std::ops::RangeInclusive<i64> = -62_135_596_800..=253_402_300_799;
const DAY: i64 = 86_400;

/// How a date is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateStyle {
    /// Numbers with the whole year: `12/29/2026`.
    Short,
    /// The month's name: `December 29, 2026`.
    Long,
    /// Hours and minutes: `3:05 PM`.
    Time,
    /// Short and Time: `12/29/2026, 3:05 PM`.
    DateAndTime,
}

impl DateStyle {
    pub const ALL: [Self; 4] = [Self::Short, Self::Long, Self::Time, Self::DateAndTime];

    pub fn name(self) -> &'static str {
        match self {
            Self::Short => "short",
            Self::Long => "long",
            Self::Time => "time",
            Self::DateAndTime => "date and time",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == name)
    }
}

/// A date and a time of day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    year: i64,
    month: u8,
    day: u8,
    hour: u8,
    minute: u8,
    second: u8,
}

fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

/// How many days a month has.
pub fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days from 1970-01-01 to the first day of a year.
fn days_before_year(year: i64) -> i64 {
    let past = year - 1;
    past * 365 + past / 4 - past / 100 + past / 400 - 719_162
}

impl Moment {
    /// A date and time from its parts. The error names the first part that
    /// is out of range.
    pub fn new(
        [year, month, day]: [i64; 3],
        [hour, minute, second]: [i64; 3],
    ) -> Result<Self, String> {
        let check = |name: &str, value: i64, range: std::ops::RangeInclusive<i64>| {
            if range.contains(&value) {
                Ok(())
            } else {
                Err(format!(
                    "{name} must be a whole number from {} to {}",
                    range.start(),
                    range.end()
                ))
            }
        };
        check("year", year, 1..=9999)?;
        check("month", month, 1..=12)?;
        check("day", day, 1..=days_in_month(year, month))?;
        check("hour", hour, 0..=23)?;
        check("minute", minute, 0..=59)?;
        check("second", second, 0..=59)?;
        Ok(Self {
            year,
            month: month as u8,
            day: day as u8,
            hour: hour as u8,
            minute: minute as u8,
            second: second as u8,
        })
    }

    /// The moment this many seconds after 1970-01-01 00:00, or before it
    /// when negative; `None` outside the years 1 to 9999.
    pub fn from_seconds(seconds: i64) -> Option<Self> {
        if !SECONDS.contains(&seconds) {
            return None;
        }
        let (days, rest) = (seconds.div_euclid(DAY), seconds.rem_euclid(DAY));
        // The mean year is a little long or short of the real one, so the
        // guess is at most one off.
        let mut year = (days * 400).div_euclid(146_097) + 1970;
        while days < days_before_year(year) {
            year -= 1;
        }
        while days >= days_before_year(year + 1) {
            year += 1;
        }
        let mut day = days - days_before_year(year) + 1;
        let mut month = 1;
        while day > days_in_month(year, month) {
            day -= days_in_month(year, month);
            month += 1;
        }
        Some(Self {
            year,
            month: month as u8,
            day: day as u8,
            hour: (rest / 3600) as u8,
            minute: (rest / 60 % 60) as u8,
            second: (rest % 60) as u8,
        })
    }

    /// `year`, `month`, `day`, `hour`, `minute` and `second`.
    pub fn parts(self) -> [(&'static str, i64); 6] {
        [
            ("year", self.year),
            ("month", self.month.into()),
            ("day", self.day.into()),
            ("hour", self.hour.into()),
            ("minute", self.minute.into()),
            ("second", self.second.into()),
        ]
    }
}

/// What a place with no style shows: `2026-12-29 15:05:00`.
impl std::fmt::Display for Moment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        } = self;
        write!(
            f,
            "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        )
    }
}

/// The table name a language's dates and money are under.
pub(super) fn row_name(tag: &LanguageTag) -> &str {
    if tag.language == "pt" && super::plural::portuguese_like_portugal(tag.region.as_deref()) {
        "pt-PT"
    } else {
        tag.language.as_str()
    }
}

fn row(language: &str) -> &'static DateRow {
    let find = |name: &str| DATE_ROWS.iter().find(|row| row.language == name);
    LanguageTag::parse(language)
        .and_then(|tag| find(row_name(&tag)))
        .or_else(|| find("en"))
        .expect("the table has English")
}

/// A date in a style for a language.
pub fn write(moment: Moment, style: DateStyle, language: &str) -> String {
    let row = row(language);
    let one = |pattern| fill(pattern, moment, row);
    match style {
        DateStyle::Short => one(row.short),
        DateStyle::Long => one(row.long),
        DateStyle::Time => one(row.time),
        DateStyle::DateAndTime => row
            .both
            .replace("{1}", &one(row.short))
            .replace("{0}", &one(row.time)),
    }
}

/// Fill a CLDR date pattern. Letters run together are one field, text in
/// single quotes is written as it is, and so is every other character.
fn fill(pattern: &str, moment: Moment, row: &DateRow) -> String {
    let mut out = String::new();
    let mut rest = pattern;
    while let Some(first) = rest.chars().next() {
        if first == '\'' {
            let text = &rest[1..];
            let end = text.find('\'').unwrap_or(text.len());
            out.push_str(&text[..end]);
            rest = text.get(end + 1..).unwrap_or("");
            continue;
        }
        let end = if first.is_ascii_alphabetic() {
            rest.find(|c| c != first).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let (field, after) = rest.split_at(end);
        rest = after;
        let mut number = |value: i64| {
            let width = field.len();
            out.push_str(&format!("{value:0width$}"));
        };
        let hour = i64::from(moment.hour);
        match first {
            'y' => number(moment.year),
            'M' if field.len() < 3 => number(moment.month.into()),
            'd' => number(moment.day.into()),
            'H' => number(hour),
            'h' => number((hour + 11) % 12 + 1),
            'm' => number(moment.minute.into()),
            'M' => out.push_str(row.months[usize::from(moment.month) - 1]),
            'a' => out.push_str(row.halves[usize::from(moment.hour >= 12)]),
            _ => out.push_str(field),
        }
    }
    out
}

#[cfg(test)]
#[path = "date_tests.rs"]
mod tests;
