//! Values in strings. A string names its places in braces, such as
//! `{count} coins for {name}`, and a script supplies the values. `\{`, `\}`
//! and `\\` write a brace or a backslash. Strings are creator and translator
//! input: a malformed string is shown as written with one problem, a place
//! with no value is shown as written, and the result is bounded.
use std::borrow::Cow;
use std::collections::BTreeMap;

/// At most this many values are given to one string.
pub const MAX_VALUES: usize = 64;
/// A place name is 1 to 64 bytes of ASCII letters, digits, `_` and `.`.
pub const MAX_VALUE_NAME_BYTES: usize = 64;
/// The longest result, the same as a Text allows.
pub const MAX_OUTPUT_BYTES: usize = crate::game_ui::MAX_UI_TEXT_BYTES;

/// One value for a place.
#[derive(Clone, Debug, PartialEq)]
pub enum FormatValue {
    Text(String),
    Integer(i64),
    Number(f64),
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
    Parser::new(template).message(false).map(|_| ())
}

/// Fill a string's places. A malformed string comes back as written.
pub fn format<'a>(template: &'a str, values: &FormatValues) -> Formatted<'a> {
    if !template.contains(['{', '}', '\\']) {
        return Formatted {
            text: Cow::Borrowed(template),
            problems: Vec::new(),
        };
    }
    let parts = match Parser::new(template).message(false) {
        Ok(parts) => parts,
        Err(problem) => {
            return Formatted {
                text: Cow::Borrowed(template),
                problems: vec![problem],
            }
        }
    };
    let mut out = Output::default();
    out.parts(&parts, values);
    let Output {
        mut text,
        mut problems,
        truncated,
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

#[derive(Debug, PartialEq)]
enum Part<'a> {
    Text(Cow<'a, str>),
    Value(&'a str),
}

#[derive(Default)]
struct Output {
    text: String,
    problems: Vec<String>,
    truncated: bool,
}

impl Output {
    fn push(&mut self, text: &str) {
        if self.truncated {
            return;
        }
        self.text.push_str(text);
        if self.text.len() > MAX_OUTPUT_BYTES {
            self.truncated = true;
        }
    }

    fn parts(&mut self, parts: &[Part<'_>], values: &FormatValues) {
        for part in parts {
            match part {
                Part::Text(text) => self.push(text),
                Part::Value(name) => match values.get(*name) {
                    Some(value) => {
                        let mut text = String::new();
                        value.write(&mut text);
                        self.push(&text);
                    }
                    None => {
                        self.push(&format!("{{{name}}}"));
                        self.problems.push(format!("no value for {{{name}}}"));
                    }
                },
            }
        }
    }
}

struct Parser<'a> {
    source: &'a str,
    position: usize,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str) -> Self {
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

    /// Text and places up to the end, or up to an unmatched `}` inside a
    /// form (left for the caller).
    fn message(&mut self, in_form: bool) -> Result<Vec<Part<'a>>, String> {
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
                    if in_form {
                        return Err("a { is not closed".into());
                    }
                    flush(&mut parts, &mut text, escaped, start, here);
                    return Ok(parts);
                }
                Some('}') if in_form => {
                    flush(&mut parts, &mut text, escaped, start, here);
                    return Ok(parts);
                }
                Some('}') => return Err("a } has no matching {".into()),
                Some('{') => {
                    flush(&mut parts, &mut text, escaped, start, here);
                    escaped = false;
                    parts.push(self.place()?);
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
                        Some(c @ ('{' | '}' | '\\')) => {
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

    /// `{name}`.
    fn place(&mut self) -> Result<Part<'a>, String> {
        self.bump();
        self.skip_spaces();
        let start = self.position;
        while self
            .peek()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        {
            self.bump();
        }
        let name = &self.source[start..self.position];
        if !valid_name(name) {
            return Err(match self.peek() {
                None => "a { is not closed".into(),
                _ => "a place needs a name such as {count}".into(),
            });
        }
        self.skip_spaces();
        match self.bump() {
            Some('}') => Ok(Part::Value(name)),
            None => Err("a { is not closed".into()),
            Some(_) => Err(format!("{{{name} must be closed with }}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(pairs: &[(&str, FormatValue)]) -> FormatValues {
        pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect()
    }

    fn text(value: &str) -> FormatValue {
        FormatValue::Text(value.into())
    }

    #[test]
    fn places_are_filled_by_name() {
        let given = values(&[
            ("name", text("Ada")),
            ("count", FormatValue::Integer(3)),
            ("ratio", FormatValue::Number(0.5)),
            ("whole", FormatValue::Number(2.0)),
        ]);
        let done = format("{name} has {count} coins, {ratio} {whole} { name }", &given);
        assert_eq!(done.text, "Ada has 3 coins, 0.5 2 Ada");
        assert!(done.problems.is_empty());
        let plain = format("No places here", &given);
        assert!(matches!(plain.text, Cow::Borrowed("No places here")));
        assert_eq!(
            format("{a.b_1}", &values(&[("a.b_1", text("x"))])).text,
            "x"
        );
    }

    #[test]
    fn braces_and_backslashes_are_escaped() {
        let given = values(&[("n", FormatValue::Integer(1))]);
        let done = format(r"\{n\} is {n}, a \\ and a \q", &given);
        assert_eq!(done.text, r"{n} is 1, a \ and a \q");
        assert!(done.problems.is_empty());
        assert_eq!(format(r"end\", &given).text, r"end\");
    }

    #[test]
    fn a_missing_value_is_shown_as_written_and_reported() {
        let done = format("Hello {name}, {count}", &values(&[("count", text("2"))]));
        assert_eq!(done.text, "Hello {name}, 2");
        assert_eq!(done.problems, ["no value for {name}"]);
    }

    #[test]
    fn malformed_strings_are_shown_as_written_with_one_problem() {
        let given = values(&[("name", text("Ada"))]);
        for (source, problem) in [
            ("Hello {name", "a { is not closed"),
            ("Hello {", "a { is not closed"),
            ("Hello }", "a } has no matching {"),
            ("Hello {}", "a place needs a name such as {count}"),
            ("Hello {na me}", "{na must be closed with }"),
            ("Hello {n-1}", "{n must be closed with }"),
            ("Hello {日本}", "a place needs a name such as {count}"),
        ] {
            let done = format(source, &given);
            assert_eq!(done.text, source);
            assert_eq!(done.problems, [problem], "{source}");
            assert_eq!(check(source), Err(problem.to_owned()));
        }
        assert_eq!(check("ok {name} \\{"), Ok(()));
    }

    #[test]
    fn the_result_is_bounded() {
        let long = "x".repeat(MAX_OUTPUT_BYTES);
        let given = values(&[("v", text(&long))]);
        let done = format("é{v}{v}{v}", &given);
        assert!(done.text.len() <= MAX_OUTPUT_BYTES);
        assert!(done.text.starts_with('é'));
        assert_eq!(done.problems.len(), 1);
        assert!(done.problems[0].contains("cut"));
        let wide = "é".repeat(MAX_OUTPUT_BYTES / 2);
        let done = format("x{v}", &values(&[("v", text(&wide))]));
        assert!(done.text.len() <= MAX_OUTPUT_BYTES);
    }

    #[test]
    fn no_input_panics() {
        let given = values(&[("a", FormatValue::Number(f64::NAN))]);
        for junk in [
            "{", "}", "{{", "}}", "\\", "{a", "{a}", "{ a ", "\\{", "{\\}", "é{a}é",
        ] {
            let _ = format(junk, &given);
            let _ = check(junk);
        }
    }
}
