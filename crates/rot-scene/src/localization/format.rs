//! Values in strings. A string names its places in braces, such as
//! `{count} coins for {name}`, and a script supplies the values. A plural
//! place picks a form by the language's plural category of a whole number:
//! `{count, plural, =0 {No coins} one {# coin} other {# coins}}`, where `#`
//! is the number. A place with a style writes a number for the language:
//! `{score, number}`, `{share, percent}` or `{left, duration}` (see
//! [`super::number`]); a plain place writes it as Rust's `{}` does.
//! `{when, date}` writes a date (see [`super::date`]), with a style after
//! another comma: `{when, date, long}`. `{price, currency, EUR}` writes
//! money (see [`super::currency`]).
//! `{action:jump}` is the Text's own place for a prompt (see
//! [`crate::game_ui::prompt`]) and passes through as written.
//! `\{`, `\}`, `\#` and `\\` write the character itself.
//! In a string with right-to-left letters, each value goes between two
//! invisible marks ([`super::direction::isolated`]), so that a number, a date
//! or a name keeps its own order and does not change that of the words.
//! Strings are creator and translator input: a malformed string is shown as
//! written with one problem, a place with no value is shown as written, and
//! the result is bounded.
use super::currency::{self, CurrencyCode};
use super::date::{self, DateStyle, Moment};
use super::direction::{has_right_to_left, isolated};
use super::number::{self, Style};
use super::plural::{self, PluralCategory};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// At most this many values are given to one string.
pub const MAX_VALUES: usize = 64;
/// A place name is 1 to 64 bytes of ASCII letters, digits, `_` and `.`.
pub const MAX_VALUE_NAME_BYTES: usize = 64;
/// The longest result, the same as a Text allows.
pub const MAX_OUTPUT_BYTES: usize = crate::game_ui::MAX_UI_TEXT_BYTES;
/// Plural places can hold plural places this deep.
pub const MAX_PLURAL_DEPTH: usize = 4;

/// One value for a place.
#[derive(Clone, Debug, PartialEq)]
pub enum FormatValue {
    Text(String),
    Integer(i64),
    Number(f64),
    /// A date and time from its parts.
    Moment(Moment),
}

impl FormatValue {
    fn write(&self, out: &mut String) {
        use std::fmt::Write as _;
        match self {
            Self::Text(text) => out.push_str(text),
            Self::Integer(value) => {
                let _ = write!(out, "{value}");
            }
            Self::Number(value) => {
                let _ = write!(out, "{value}");
            }
            Self::Moment(moment) => {
                let _ = write!(out, "{moment}");
            }
        }
    }

    /// The value as a date: its own, or a number's seconds from 1970-01-01
    /// 00:00 in UTC, down to the whole second.
    fn moment(&self) -> Option<Moment> {
        match self {
            Self::Moment(moment) => Some(*moment),
            _ => Moment::from_seconds(match self.number()? {
                number::Value::Integer(seconds) => seconds,
                // `as` saturates, which is out of range either way.
                number::Value::Float(seconds) => seconds.floor() as i64,
            }),
        }
    }

    /// The value as a number to write in a style, if it is one. Text is
    /// read as a whole number, else as a finite decimal.
    fn number(&self) -> Option<number::Value> {
        match self {
            Self::Integer(value) => Some(number::Value::Integer(*value)),
            Self::Number(value) => Some(number::Value::Float(*value)),
            Self::Text(text) => {
                let text = text.trim();
                text.parse().map(number::Value::Integer).ok().or_else(|| {
                    text.parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .map(number::Value::Float)
                })
            }
            Self::Moment(_) => None,
        }
    }

    /// The value as a whole number, if it is one.
    fn whole(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            Self::Number(value)
                if value.fract() == 0.0 && (i64::MIN as f64..i64::MAX as f64).contains(value) =>
            {
                Some(*value as i64)
            }
            Self::Text(text) => text.trim().parse().ok(),
            Self::Number(_) | Self::Moment(_) => None,
        }
    }
}

/// Values by place name.
pub type FormatValues = BTreeMap<String, FormatValue>;

/// A formatted string and what was wrong with it, if anything.
#[derive(Debug, PartialEq)]
pub struct Formatted<'a> {
    pub text: Cow<'a, str>,
    pub problems: Vec<String>,
}

/// Whether a place name is valid.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_VALUE_NAME_BYTES
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.')
}

/// Check a string's syntax without values.
pub fn check(template: &str) -> Result<(), String> {
    Parser::new(template).message(0).map(|_| ())
}

/// Fill a string's places, choosing plural forms by `language`'s rules. A
/// malformed string comes back as written.
pub fn format<'a>(template: &'a str, values: &FormatValues, language: &str) -> Formatted<'a> {
    format_with(template, values, language, &|_| None)
}

/// [`format`] for a Text, whose `prompts` give what an `{action:jump}` place
/// shows; `None` leaves the place as written.
pub(crate) fn format_with<'a>(
    template: &'a str,
    values: &FormatValues,
    language: &str,
    prompts: &dyn Fn(&str) -> Option<String>,
) -> Formatted<'a> {
    if !template.contains(['{', '}', '\\']) {
        return Formatted {
            text: Cow::Borrowed(template),
            problems: Vec::new(),
        };
    }
    let parts = match Parser::new(template).message(0) {
        Ok(parts) => parts,
        Err(problem) => {
            return Formatted {
                text: Cow::Borrowed(template),
                problems: vec![problem],
            }
        }
    };
    let mut out = Output {
        language,
        prompts,
        // A string that is one value has nothing beside it to keep apart.
        isolate: !matches!(&parts[..], [one] if !matches!(one, Part::Plural { .. }))
            && (has_right_to_left(template)
                || values.values().any(
                    |value| matches!(value, FormatValue::Text(text) if has_right_to_left(text)),
                )),
        text: String::new(),
        problems: Vec::new(),
        truncated: false,
    };
    out.parts(&parts, values, None);
    let Output {
        mut text,
        mut problems,
        truncated,
        ..
    } = out;
    if truncated {
        let mut end = MAX_OUTPUT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        problems.push(format!(
            "the result is longer than {} KiB and was cut",
            MAX_OUTPUT_BYTES / 1024
        ));
    }
    Formatted {
        text: Cow::Owned(text),
        problems,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Selector {
    Exact(i64),
    Category(PluralCategory),
}

#[derive(Debug, PartialEq)]
pub(super) enum Part<'a> {
    Text(Cow<'a, str>),
    Value(&'a str),
    /// `{action:jump}`, by its action ID.
    Action(&'a str),
    /// `{name, number}` and the other styles.
    Styled {
        name: &'a str,
        style: Style,
    },
    /// `{name, date}` and `{name, date, style}`.
    Date {
        name: &'a str,
        style: DateStyle,
    },
    /// `{name, currency, CODE}`.
    Currency {
        name: &'a str,
        code: CurrencyCode,
    },
    /// `#` inside a plural form.
    Number,
    Plural {
        name: &'a str,
        forms: Vec<(Selector, Vec<Part<'a>>)>,
    },
}

struct Output<'l> {
    language: &'l str,
    prompts: &'l dyn Fn(&str) -> Option<String>,
    /// Keep each value's order apart from the text around it.
    isolate: bool,
    text: String,
    problems: Vec<String>,
    truncated: bool,
}

impl Output<'_> {
    fn push(&mut self, text: &str) {
        if self.truncated {
            return;
        }
        self.text.push_str(text);
        if self.text.len() > MAX_OUTPUT_BYTES {
            self.truncated = true;
        }
    }

    /// What a value was written as.
    fn value(&mut self, text: &str) {
        if self.isolate {
            self.push(&isolated(text));
        } else {
            self.push(text);
        }
    }

    fn problem(&mut self, problem: String) {
        if !self.problems.contains(&problem) {
            self.problems.push(problem);
        }
    }

    /// A place whose value `write` turns into text. One it cannot is written
    /// plainly and reported as not being `wanted`.
    fn written(
        &mut self,
        values: &FormatValues,
        name: &str,
        wanted: &str,
        write: impl Fn(&FormatValue) -> Option<String>,
    ) {
        let Some(value) = values.get(name) else {
            self.push(&format!("{{{name}}}"));
            self.problem(format!("no value for {{{name}}}"));
            return;
        };
        match write(value) {
            Some(text) => self.value(&text),
            None => {
                let mut text = String::new();
                value.write(&mut text);
                self.value(&text);
                self.problem(format!("{{{name}}} is not {wanted}"));
            }
        }
    }

    /// `number` is what `#` shows in the innermost plural form.
    fn parts(&mut self, parts: &[Part<'_>], values: &FormatValues, number: Option<&str>) {
        for part in parts {
            match part {
                Part::Text(text) => self.push(text),
                Part::Number => self.value(number.unwrap_or("#")),
                Part::Action(action) => match (self.prompts)(action) {
                    Some(prompt) => self.value(&prompt),
                    None => self.push(&format!("{{action:{action}}}")),
                },
                Part::Value(name) => match values.get(*name) {
                    Some(value) => {
                        let mut text = String::new();
                        value.write(&mut text);
                        self.value(&text);
                    }
                    None => {
                        self.push(&format!("{{{name}}}"));
                        self.problem(format!("no value for {{{name}}}"));
                    }
                },
                Part::Styled { name, style } => {
                    let language = self.language;
                    self.written(values, name, "a number", |value| {
                        let number = value.number()?;
                        Some(number::write(number, *style, None, language))
                    });
                }
                Part::Date { name, style } => {
                    let language = self.language;
                    self.written(values, name, "a date", |value| {
                        Some(date::write(value.moment()?, *style, language))
                    });
                }
                Part::Currency { name, code } => {
                    let language = self.language;
                    self.written(values, name, "a number", |value| {
                        Some(currency::write(value.number()?, *code, language))
                    });
                }
                Part::Plural { name, forms } => {
                    let value = values.get(*name);
                    let whole = value.and_then(FormatValue::whole);
                    let shown = match value {
                        Some(value) => {
                            let mut text = String::new();
                            value.write(&mut text);
                            text
                        }
                        None => format!("{{{name}}}"),
                    };
                    match (value, whole) {
                        (None, _) => self.problem(format!("no value for {{{name}}}")),
                        (Some(_), None) => {
                            self.problem(format!("{{{name}}} is not a whole number"));
                        }
                        _ => {}
                    }
                    let category = whole.map(|number| plural::category(self.language, number));
                    let form = forms
                        .iter()
                        .find(|(selector, _)| {
                            whole.is_some_and(|number| *selector == Selector::Exact(number))
                        })
                        .or_else(|| {
                            forms.iter().find(|(selector, _)| {
                                category.is_some_and(|category| {
                                    *selector == Selector::Category(category)
                                })
                            })
                        })
                        .or_else(|| {
                            forms.iter().find(|(selector, _)| {
                                *selector == Selector::Category(PluralCategory::Other)
                            })
                        });
                    if let Some((_, form)) = form {
                        self.parts(form, values, Some(&shown));
                    }
                }
            }
        }
    }
}

pub(super) struct Parser<'a> {
    source: &'a str,
    position: usize,
}

impl<'a> Parser<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self {
            source,
            position: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.source[self.position..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let next = self.peek()?;
        self.position += next.len_utf8();
        Some(next)
    }

    fn skip_spaces(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn word(&mut self, allowed: impl Fn(char) -> bool) -> &'a str {
        let start = self.position;
        while self.peek().is_some_and(&allowed) {
            self.bump();
        }
        &self.source[start..self.position]
    }

    /// Text and places up to the end, or, inside a plural form (`depth` above
    /// 0), up to the form's closing `}`, which is left for the caller.
    pub(super) fn message(&mut self, depth: usize) -> Result<Vec<Part<'a>>, String> {
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut start = self.position;
        let mut escaped = false;
        let source = self.source;
        let flush = |parts: &mut Vec<Part<'a>>, text: &mut String, escaped: bool, start, end| {
            if escaped {
                if !text.is_empty() {
                    parts.push(Part::Text(Cow::Owned(std::mem::take(text))));
                }
            } else if end > start {
                parts.push(Part::Text(Cow::Borrowed(&source[start..end])));
            }
        };
        loop {
            let here = self.position;
            match self.peek() {
                None => {
                    if depth > 0 {
                        return Err("a { is not closed".into());
                    }
                    flush(&mut parts, &mut text, escaped, start, here);
                    return Ok(parts);
                }
                Some('}') if depth > 0 => {
                    flush(&mut parts, &mut text, escaped, start, here);
                    return Ok(parts);
                }
                Some('}') => return Err("a } has no matching {".into()),
                Some('{') => {
                    flush(&mut parts, &mut text, escaped, start, here);
                    escaped = false;
                    parts.push(self.place(depth)?);
                    start = self.position;
                }
                Some('#') if depth > 0 => {
                    flush(&mut parts, &mut text, escaped, start, here);
                    escaped = false;
                    self.bump();
                    parts.push(Part::Number);
                    start = self.position;
                }
                Some('\\') => {
                    self.bump();
                    let next = self.peek();
                    if !escaped {
                        text.push_str(&self.source[start..here]);
                        escaped = true;
                    }
                    match next {
                        Some(c @ ('{' | '}' | '\\' | '#')) => {
                            self.bump();
                            text.push(c);
                        }
                        _ => text.push('\\'),
                    }
                }
                Some(c) => {
                    self.bump();
                    if escaped {
                        text.push(c);
                    }
                }
            }
        }
    }

    /// `{name}`, `{name, style}`, `{name, date, style}`,
    /// `{name, currency, CODE}`, `{name, plural, forms}` or `{action:id}`.
    fn place(&mut self, depth: usize) -> Result<Part<'a>, String> {
        let source = self.source;
        if let Some((action, length)) =
            crate::game_ui::prompt::action_place(&source[self.position..])
        {
            self.position += length;
            return Ok(Part::Action(action));
        }
        self.bump();
        self.skip_spaces();
        let name = self.word(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.');
        if !valid_name(name) {
            return Err(match self.peek() {
                None => "a { is not closed".into(),
                _ => "a place needs a name such as {count}".into(),
            });
        }
        self.skip_spaces();
        match self.bump() {
            Some('}') => Ok(Part::Value(name)),
            Some(',') => {
                let after = self.position;
                self.skip_spaces();
                let word = self.word(|c| c.is_ascii_alphabetic());
                self.skip_spaces();
                if matches!(word, "date" | "currency") {
                    return self.date_or_currency(name, word);
                }
                if !word.is_empty() && word != "plural" && self.peek() == Some('}') {
                    self.bump();
                    return Style::parse(word)
                        .map(|style| Part::Styled { name, style })
                        .ok_or_else(|| {
                            format!(
                                "{word} is not a style; use number, percent, duration, \
                                 date or currency"
                            )
                        });
                }
                self.position = after;
                self.plural(name, depth)
            }
            None => Err("a { is not closed".into()),
            Some(_) => Err(format!("{{{name} must be closed with }}")),
        }
    }

    /// The rest of `{name, date, long}` or `{name, currency, EUR}` after the
    /// word `date` or `currency`.
    fn date_or_currency(&mut self, name: &'a str, word: &str) -> Result<Part<'a>, String> {
        let choice = match self.bump() {
            Some('}') => "",
            Some(',') => {
                let choice = self.word(|c| c.is_ascii_alphanumeric() || c == ' ').trim();
                if self.bump() != Some('}') {
                    return Err(format!("{{{name} must be closed with }}"));
                }
                choice
            }
            None => return Err("a { is not closed".into()),
            Some(_) => return Err(format!("{{{name} must be closed with }}")),
        };
        if word == "currency" {
            return CurrencyCode::parse(choice)
                .map(|code| Part::Currency { name, code })
                .ok_or_else(|| {
                    format!("write {{{name}, currency, EUR}} with a three-letter code")
                });
        }
        let style = match choice {
            "" => Some(DateStyle::Short),
            choice => DateStyle::parse(choice),
        };
        style
            .map(|style| Part::Date { name, style })
            .ok_or_else(|| {
                format!("{choice} is not a date style; use short, long, time or date and time")
            })
    }

    /// The rest of `{name, plural, =0 {…} one {…} other {…}}` after the
    /// first comma.
    fn plural(&mut self, name: &'a str, depth: usize) -> Result<Part<'a>, String> {
        let usage = || format!("write {{{name}, plural, one {{# item}} other {{# items}}}}");
        self.skip_spaces();
        if self.word(|c| c.is_ascii_alphabetic()) != "plural" {
            return Err(usage());
        }
        self.skip_spaces();
        if self.bump() != Some(',') {
            return Err(usage());
        }
        if depth >= MAX_PLURAL_DEPTH {
            return Err(format!(
                "plural places can be nested at most {MAX_PLURAL_DEPTH} deep"
            ));
        }
        let mut forms = Vec::new();
        loop {
            self.skip_spaces();
            let selector = match self.peek() {
                None => return Err("a { is not closed".into()),
                Some('}') => {
                    self.bump();
                    break;
                }
                Some('=') => {
                    self.bump();
                    let digits = self.word(|c| c.is_ascii_digit() || c == '-');
                    Selector::Exact(
                        digits
                            .parse()
                            .map_err(|_| format!("={digits} is not a whole number"))?,
                    )
                }
                Some(_) => {
                    let word = self.word(|c| c.is_ascii_alphabetic());
                    if word.is_empty() {
                        return Err(usage());
                    }
                    Selector::Category(PluralCategory::parse(word).ok_or_else(|| {
                        format!("{word} is not a plural form; use zero, one, two, few, many, other or =N")
                    })?)
                }
            };
            self.skip_spaces();
            if self.bump() != Some('{') {
                return Err(format!(
                    "{{{name}: each plural form needs its text in braces"
                ));
            }
            let form = self.message(depth + 1)?;
            self.bump();
            forms.push((selector, form));
        }
        if !forms
            .iter()
            .any(|(selector, _)| *selector == Selector::Category(PluralCategory::Other))
        {
            return Err(format!("{{{name}, plural}} needs an other form"));
        }
        Ok(Part::Plural { name, forms })
    }
}

#[cfg(test)]
#[path = "format_tests.rs"]
mod tests;
