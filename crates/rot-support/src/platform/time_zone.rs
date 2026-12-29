//! The player's time zone: how far the clock on the wall is from UTC at a
//! moment. `host.locale.date` and `host.locale.date_parts` use it when a
//! script asks for local time.
//!
//! It is read once per process, where a game that a person plays starts. A
//! headless run, a Play Check and the Build's check run are never given it:
//! they stay in UTC, so nothing recorded depends on the machine.
//!
//! - Linux and macOS: `TZ` when it is set, else `/etc/localtime`. Zone files
//!   (RFC 9636) hold the dates the clock changed and a rule for later ones,
//!   so a date in summer is written in summer time also in winter.
//! - Windows: the computer's offset now, for every date. A date on the other
//!   side of a clock change is an hour off.
use std::sync::{Arc, OnceLock};

/// Zone files are a few KiB; a larger one is not read.
const MAX_ZONE_BYTES: u64 = 1024 * 1024;
const DAY: i64 = 86_400;

/// Offsets from UTC in seconds, east positive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeZone {
    /// The offset before the first change.
    first: i32,
    /// From each UTC second on, the offset. Sorted.
    changes: Vec<(i64, i32)>,
    /// After the last change.
    rule: Option<Rule>,
}

impl TimeZone {
    /// The same offset at every moment.
    pub fn fixed(offset: i32) -> Self {
        Self {
            first: offset,
            ..Self::default()
        }
    }

    /// Seconds to add to this moment, in seconds from 1970-01-01 00:00 UTC,
    /// for the local clock.
    pub fn offset_at(&self, seconds: i64) -> i32 {
        let after = self.changes.partition_point(|(from, _)| *from <= seconds);
        match &self.rule {
            Some(rule) if after == self.changes.len() => rule.offset_at(seconds),
            _ if after == 0 => self.first,
            _ => self.changes[after - 1].1,
        }
    }

    /// A zone file's content.
    pub fn from_zone_file(bytes: &[u8]) -> Option<Self> {
        let first = Header::read(bytes)?;
        if first.version == 0 {
            return Self::from_block(bytes, &first, 4, None);
        }
        // A newer file repeats itself with 64-bit times, then the rule.
        let second = bytes.get(44 + first.length(4)?..)?;
        let header = Header::read(second)?;
        let rule = second.get(44 + header.length(8)?..)?;
        let rule = std::str::from_utf8(rule).ok()?.trim_matches('\n');
        Self::from_block(second, &header, 8, Rule::parse(rule))
    }

    fn from_block(bytes: &[u8], header: &Header, width: usize, rule: Option<Rule>) -> Option<Self> {
        let times = bytes.get(44..)?;
        let indexes = times.get(header.times * width..)?;
        let types = indexes.get(header.times..)?;
        let offset = |index: usize| -> Option<i32> {
            let record = types.get(..header.types * 6)?.get(index * 6..)?;
            record.first_chunk().map(|bytes| i32::from_be_bytes(*bytes))
        };
        let mut changes = Vec::with_capacity(header.times);
        for index in 0..header.times {
            let time = times.get(index * width..)?;
            let time = if width == 8 {
                i64::from_be_bytes(*time.first_chunk()?)
            } else {
                i32::from_be_bytes(*time.first_chunk()?).into()
            };
            changes.push((time, offset(usize::from(*indexes.get(index)?))?));
        }
        changes.is_sorted_by_key(|(time, _)| *time).then_some(Self {
            first: offset(0)?,
            changes,
            rule,
        })
    }
}

/// The counts in a zone file's header.
struct Header {
    version: u8,
    universal: usize,
    standard: usize,
    leaps: usize,
    times: usize,
    types: usize,
    names: usize,
}

impl Header {
    fn read(bytes: &[u8]) -> Option<Self> {
        if !bytes.starts_with(b"TZif") {
            return None;
        }
        let count = |index: usize| -> Option<usize> {
            let bytes = bytes.get(20 + index * 4..)?.first_chunk()?;
            usize::try_from(u32::from_be_bytes(*bytes))
                .ok()
                .filter(|count| *count as u64 <= MAX_ZONE_BYTES)
        };
        Some(Self {
            version: *bytes.get(4)?,
            universal: count(0)?,
            standard: count(1)?,
            leaps: count(2)?,
            times: count(3)?,
            types: count(4)?,
            names: count(5)?,
        })
    }

    /// The bytes after the header.
    fn length(&self, width: usize) -> Option<usize> {
        [
            self.times * (width + 1),
            self.types * 6,
            self.names,
            self.leaps * (width + 4),
            self.standard,
            self.universal,
        ]
        .into_iter()
        .try_fold(0usize, usize::checked_add)
    }
}

/// A `TZ` rule such as `CET-1CEST,M3.5.0,M10.5.0/3`.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    standard: i32,
    summer: Option<Summer>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Summer {
    offset: i32,
    /// When it starts and ends, on the clock in force before each.
    from: Change,
    to: Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Change {
    day: ChangeDay,
    /// Seconds after 00:00 of the day.
    time: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChangeDay {
    /// Day 1 to 365, never counting February 29.
    Julian(i64),
    /// Day 0 to 365.
    Ordinal(i64),
    /// A weekday (0 is Sunday) of a week (5 is the last) of a month.
    Weekday { month: i64, week: i64, day: i64 },
}

fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_before_year(year: i64) -> i64 {
    let past = year - 1;
    past * 365 + past.div_euclid(4) - past.div_euclid(100) + past.div_euclid(400) - 719_162
}

fn days_before_month(year: i64, month: i64) -> i64 {
    const DAYS: [i64; 13] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334, 365];
    DAYS[month as usize - 1] + i64::from(month > 2 && leap(year))
}

impl Change {
    /// The change in a year, in seconds from 1970 on the local clock.
    fn seconds(&self, year: i64) -> i64 {
        let start = days_before_year(year);
        let day = match self.day {
            ChangeDay::Julian(day) => start + day - 1 + i64::from(leap(year) && day >= 60),
            ChangeDay::Ordinal(day) => start + day,
            ChangeDay::Weekday { month, week, day } => {
                let first = start + days_before_month(year, month);
                // 1970-01-01 was a Thursday.
                let weekday = (first + 4).rem_euclid(7);
                let next = start + days_before_month(year, month + 1);
                let mut at = first + (day - weekday).rem_euclid(7) + (week - 1) * 7;
                while at >= next {
                    at -= 7;
                }
                at
            }
        };
        day * DAY + i64::from(self.time)
    }
}

impl Rule {
    fn offset_at(&self, seconds: i64) -> i32 {
        let Some(summer) = &self.summer else {
            return self.standard;
        };
        let local = seconds + i64::from(self.standard);
        let mut year = (local.div_euclid(DAY) * 400).div_euclid(146_097) + 1970;
        while local.div_euclid(DAY) < days_before_year(year) {
            year -= 1;
        }
        while local.div_euclid(DAY) >= days_before_year(year + 1) {
            year += 1;
        }
        let from = summer.from.seconds(year) - i64::from(self.standard);
        let to = summer.to.seconds(year) - i64::from(summer.offset);
        // South of the equator summer spans the new year.
        let on = if from < to {
            (from..to).contains(&seconds)
        } else {
            !(to..from).contains(&seconds)
        };
        if on {
            summer.offset
        } else {
            self.standard
        }
    }

    fn parse(text: &str) -> Option<Self> {
        let mut text = RuleText(text);
        text.name()?;
        // `TZ` counts west as positive.
        let standard = -text.time(24)?;
        if text.0.is_empty() {
            return Some(Self {
                standard,
                summer: None,
            });
        }
        text.name()?;
        let offset = if text.0.starts_with(',') {
            standard + 3600
        } else {
            -text.time(24)?
        };
        let from = text.change()?;
        let to = text.change()?;
        text.0.is_empty().then_some(Self {
            standard,
            summer: Some(Summer { offset, from, to }),
        })
    }
}

struct RuleText<'a>(&'a str);

impl RuleText<'_> {
    /// A zone's short name: letters, or anything between `<` and `>`.
    fn name(&mut self) -> Option<()> {
        let end = match self.0.strip_prefix('<') {
            Some(quoted) => quoted.find('>')? + 2,
            None => self
                .0
                .find(|c: char| !c.is_ascii_alphabetic())
                .unwrap_or(self.0.len()),
        };
        self.0 = &self.0[end..];
        (end >= 3).then_some(())
    }

    fn take(&mut self, mark: char) -> bool {
        let rest = self.0.strip_prefix(mark);
        self.0 = rest.unwrap_or(self.0);
        rest.is_some()
    }

    fn number(&mut self, range: std::ops::RangeInclusive<i64>) -> Option<i64> {
        let end = self
            .0
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(self.0.len());
        let (digits, rest) = self.0.split_at(end);
        self.0 = rest;
        digits
            .parse()
            .ok()
            .filter(|number| digits.len() <= 3 && range.contains(number))
    }

    /// `[+-]hh[:mm[:ss]]` in seconds.
    fn time(&mut self, hours: i64) -> Option<i32> {
        let negative = self.take('-');
        if !negative {
            self.take('+');
        }
        let mut seconds = self.number(0..=hours)? * 3600;
        for unit in [60, 1] {
            if self.take(':') {
                seconds += self.number(0..=59)? * unit;
            } else {
                break;
            }
        }
        let seconds = i32::try_from(seconds).ok()?;
        Some(if negative { -seconds } else { seconds })
    }

    /// `,M3.5.0/2`, `,J60` or `,59`.
    fn change(&mut self) -> Option<Change> {
        if !self.take(',') {
            return None;
        }
        let day = if self.take('M') {
            let month = self.number(1..=12)?;
            let week = self.take('.').then(|| self.number(1..=5))??;
            let day = self.take('.').then(|| self.number(0..=6))??;
            ChangeDay::Weekday { month, week, day }
        } else if self.take('J') {
            ChangeDay::Julian(self.number(1..=365)?)
        } else {
            ChangeDay::Ordinal(self.number(0..=365)?)
        };
        // RFC 9636 allows -167 to 167 hours.
        let time = if self.take('/') {
            self.time(167)?
        } else {
            2 * 3600
        };
        Some(Change { day, time })
    }
}

/// This computer's zone, read by the first call; UTC when it cannot be read.
pub fn local_time_zone() -> Arc<TimeZone> {
    static ZONE: OnceLock<Arc<TimeZone>> = OnceLock::new();
    ZONE.get_or_init(|| Arc::new(read_time_zone())).clone()
}

#[cfg(not(windows))]
fn read_time_zone() -> TimeZone {
    let read = |path: &str| {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path).ok()?;
        file.metadata().ok().filter(std::fs::Metadata::is_file)?;
        file.take(MAX_ZONE_BYTES).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    };
    let name = std::env::var_os("TZ").map(|name| name.to_string_lossy().into_owned());
    zone_from(name.as_deref(), read).unwrap_or_default()
}

/// `TZ` names a zone file, such as `Europe/Paris`, or is a rule. Unset, the
/// system's own file counts; set and empty, UTC.
#[cfg(any(not(windows), test))]
fn zone_from(name: Option<&str>, read: impl Fn(&str) -> Option<Vec<u8>>) -> Option<TimeZone> {
    let Some(name) = name else {
        return TimeZone::from_zone_file(&read("/etc/localtime")?);
    };
    let name = name.strip_prefix(':').unwrap_or(name);
    if name.is_empty() {
        return None;
    }
    let file = if name.starts_with('/') {
        read(name)
    } else if name.split('/').any(|part| part == "..") {
        None
    } else {
        [
            "/usr/share/zoneinfo/",
            "/var/db/timezone/zoneinfo/",
            "/etc/zoneinfo/",
        ]
        .iter()
        .find_map(|folder| read(&format!("{folder}{name}")))
    };
    match file {
        Some(bytes) => TimeZone::from_zone_file(&bytes),
        None => Rule::parse(name).map(|rule| TimeZone {
            first: rule.standard,
            changes: Vec::new(),
            rule: Some(rule),
        }),
    }
}

#[cfg(windows)]
fn read_time_zone() -> TimeZone {
    super::local_time::offset_now().map_or_else(TimeZone::default, TimeZone::fixed)
}

#[cfg(test)]
#[path = "time_zone_tests.rs"]
mod tests;
