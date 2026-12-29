//! The editor's **Test: Long Text** preview: each string about 40% longer,
//! in brackets and with accented letters, so text nobody translated and text
//! that overflows its box both stand out before a translator starts.
//!
//! Only literal text changes. The string is read with the formatter's own
//! parser, so places, plural keywords and selectors, `#`, `\{`-style escapes
//! and Rich Text tags and `&lt;`-style escapes come out exact, and each
//! plural form is lengthened on its own. A string the parser rejects is
//! left as it is, as the formatter shows it.
use super::format::{Parser, Part, Selector, MAX_OUTPUT_BYTES};
use crate::game_ui::rich;
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The ASCII letters that have an accented form, and those forms, in the
/// same order. Every one is in Latin-1 or Latin Extended-A, which the
/// built-in game font draws. B, F, M, P, Q, V and X have none there and
/// stay plain.
const PLAIN: &str = "ACDEGHIJKLNORSTUWYZacdeghijklnorstuwyz";
const ACCENTED: &str = "ÅĆĎÉĜĤÎĴĶĹŃÖŔŠŤÛŴÝŽåćďéĝĥîĵķĺńöŕšťûŵýž";
/// What pads a piece of text.
const PAD: char = '~';

/// Every character the lengthening adds to a string, for font checks.
pub fn added_characters() -> impl Iterator<Item = char> {
    ['[', ']', PAD].into_iter().chain(ACCENTED.chars())
}

fn accent(c: char) -> char {
    PLAIN
        .find(c)
        .and_then(|index| ACCENTED.chars().nth(index))
        .unwrap_or(c)
}

/// A string lengthened for the test preview, or as written when the
/// formatter would reject it or the result would pass a Text's size.
pub fn lengthen(template: &str) -> String {
    let Ok(parts) = Parser::new(template).message(0) else {
        return template.to_owned();
    };
    let mut out = String::with_capacity(template.len() * 2 + 2);
    out.push('[');
    write_parts(&mut out, &parts, false);
    out.push(']');
    if out.len() > MAX_OUTPUT_BYTES {
        return template.to_owned();
    }
    out
}

/// The language the test preview lengthens, and the one scripts see while
/// it shows: the fallback language when one is set, else the language a run
/// with no system languages starts in (the default, else the first column).
pub fn base_language(settings: &super::LocalizationSettings, columns: &[String]) -> Option<String> {
    let none: &[&str] = &[];
    settings
        .fallback(columns)
        .or_else(|| settings.start_language(columns, none))
}

/// Each string of a language lengthened.
pub fn lengthen_all(strings: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    strings
        .iter()
        .map(|(key, text)| (key.clone(), lengthen(text)))
        .collect()
}

/// A copy of the table with one column's strings lengthened. Nothing else
/// changes; an unknown column changes nothing.
pub fn lengthen_column(table: &super::StringTable, language: &str) -> super::StringTable {
    let mut copy = table.clone();
    if let Some(column) = table.languages.iter().position(|name| name == language) {
        for cells in copy.rows.values_mut() {
            if let Some(cell) = cells.get_mut(column).filter(|cell| !cell.is_empty()) {
                *cell = lengthen(cell);
            }
        }
    }
    copy
}

fn write_parts(out: &mut String, parts: &[Part<'_>], in_form: bool) {
    for part in parts {
        match part {
            Part::Text(text) => write_text(out, text, in_form),
            Part::Number => out.push('#'),
            Part::Value(name) => {
                let _ = write!(out, "{{{name}}}");
            }
            Part::Action(action) => {
                let _ = write!(out, "{{action:{action}}}");
            }
            Part::Styled { name, style } => {
                let _ = write!(out, "{{{name}, {}}}", style.name());
            }
            Part::Date { name, style } => {
                let _ = write!(out, "{{{name}, date, {}}}", style.name());
            }
            Part::Currency { name, code } => {
                let _ = write!(out, "{{{name}, currency, {}}}", code.as_str());
            }
            Part::Plural { name, forms } => {
                let _ = write!(out, "{{{name}, plural,");
                for (selector, form) in forms {
                    let _ = match selector {
                        Selector::Exact(number) => write!(out, " ={number} {{"),
                        Selector::Category(category) => write!(out, " {} {{", category.name()),
                    };
                    write_parts(out, form, true);
                    out.push('}');
                }
                out.push('}');
            }
        }
    }
}

/// One piece of literal text: letters accented, markup kept, and padding
/// of 40% of its characters, rounded up, before its trailing spaces.
fn write_text(out: &mut String, text: &str, in_form: bool) {
    let body_end = text.trim_end().len();
    let mut count = 0usize;
    let mut padded = body_end == 0;
    let mut at = 0;
    let pad = |out: &mut String, count: usize| {
        for _ in 0..(count * 2).div_ceil(5) {
            out.push(PAD);
        }
    };
    while at < text.len() {
        if !padded && at >= body_end {
            pad(out, count);
            padded = true;
        }
        let here = &text[at..];
        if let Some(length) = rich::markup_len(here) {
            for c in here[..length].chars() {
                push_literal(out, c, in_form);
            }
            at += length;
            continue;
        }
        let c = here.chars().next().unwrap_or_default();
        count += 1;
        push_literal(out, accent(c), in_form);
        at += c.len_utf8().max(1);
    }
    if !padded {
        pad(out, count);
    }
}

/// A character of literal text, escaped as the parser reads it back.
fn push_literal(out: &mut String, c: char, in_form: bool) {
    if matches!(c, '{' | '}' | '\\') || c == '#' && in_form {
        out.push('\\');
    }
    out.push(c);
}

#[cfg(test)]
mod tests {
    use super::super::format::{check, format, FormatValue, FormatValues};
    use super::*;

    fn filled(template: &str, pairs: &[(&str, FormatValue)]) -> String {
        let values: FormatValues = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect();
        let done = format(template, &values, "en");
        assert!(done.problems.is_empty(), "{template}: {:?}", done.problems);
        done.text.into_owned()
    }

    #[test]
    fn a_string_is_longer_in_brackets_and_accented() {
        assert_eq!(lengthen("Play"), "[Pĺåý~~]");
        assert_eq!(lengthen("Quit"), "[Qûîť~~]");
        let sentence = "Press any key to continue";
        let long = lengthen(sentence);
        assert_eq!(long, "[Pŕéšš åńý ķéý ťö ćöńťîńûé~~~~~~~~~~]");
        let (before, after) = (sentence.chars().count(), long.chars().count());
        assert!(after * 10 >= before * 14, "{before} -> {after}");
        // Letters with no accented form the font draws, digits and other
        // scripts stay as they are; only padding is added.
        assert_eq!(lengthen("BFMPQVX 42 プレイ"), "[BFMPQVX 42 プレイ~~~~~~]");
        assert_eq!(PLAIN.chars().count(), ACCENTED.chars().count());
    }

    #[test]
    fn places_plurals_and_escapes_still_fill() {
        let welcome = lengthen("Welcome, {name}");
        assert_eq!(welcome, "[Ŵéĺćömé,~~~~ {name}]");
        assert_eq!(
            filled(&welcome, &[("name", FormatValue::Text("Ada".into()))]),
            "[Ŵéĺćömé,~~~~ Ada]"
        );
        let coins = lengthen("{count, plural, =0 {No coins yet} one {# coin} other {# coins}}");
        assert_eq!(
            coins,
            "[{count, plural, =0 {Ńö ćöîńš ýéť~~~~~} one {# ćöîń~~} other {# ćöîńš~~~}}]"
        );
        let say = |count| filled(&coins, &[("count", FormatValue::Integer(count))]);
        assert_eq!(say(0), "[Ńö ćöîńš ýéť~~~~~]");
        assert_eq!(say(1), "[1 ćöîń~~]");
        assert_eq!(say(1234), "[1234 ćöîńš~~~]");
        // Escapes write the same characters, a nested plural still picks.
        let escaped = lengthen(r"\{x\} {n, plural, other {\# # {m, plural, one {a} other {b}}}}");
        assert_eq!(check(&escaped), Ok(()));
        assert_eq!(
            filled(
                &escaped,
                &[
                    ("n", FormatValue::Integer(3)),
                    ("m", FormatValue::Integer(1))
                ]
            ),
            "[{x}~~ #~ 3 å~]"
        );
        // A style in a place is kept.
        assert_eq!(lengthen("{score, number} pts"), "[{score, number} pťš~~]");
    }

    #[test]
    fn rich_text_tags_and_escapes_are_kept() {
        let long = lengthen("<b>Gold</b> &lt;3 <color=#ffa500>Sun</color>");
        assert_eq!(long, "[<b>Ĝöĺď</b> &lt;3 <color=#ffa500>Šûń</color>~~~~]");
        let runs = rich::parse(&long).unwrap();
        assert!(runs.iter().any(|run| run.bold && run.text == "Ĝöĺď"));
        assert!(runs.iter().any(|run| run.text.contains("<3")));
        // A tag split by a place, and a colour inside a plural form, whose
        // `#` the source escapes.
        let split = lengthen("<color={c}>Hi</color>");
        assert_eq!(split, "[<color={c}>Ĥî</color>~~]");
        let form = lengthen(r"{n, plural, other {<color=\#f00>#</color> left}}");
        assert_eq!(
            filled(&form, &[("n", FormatValue::Integer(2))]),
            "[<color=#f00>2</color> ĺéfť~~]"
        );
    }

    #[test]
    fn a_rejected_or_oversized_string_is_left_as_written() {
        for broken in ["Hello {name", "a } b", "{n, plural, one {x}}"] {
            assert_eq!(lengthen(broken), broken);
        }
        let huge = "a".repeat(MAX_OUTPUT_BYTES / 2);
        assert_eq!(lengthen(&huge), huge);
    }

    #[test]
    fn only_the_named_column_changes() {
        let table = super::super::StringTable::parse("key,en,fr\nplay,Play,Jouer\nquit,,Quitter\n")
            .unwrap();
        let long = lengthen_column(&table, "en");
        assert_eq!(long.languages, table.languages);
        assert_eq!(long.rows["play"], ["[Pĺåý~~]", "Jouer"]);
        assert_eq!(long.rows["quit"], ["", "Quitter"]);
        assert_eq!(lengthen_column(&table, "de"), table);
        assert_eq!(lengthen_all(&table.strings_for(1))["play"], "[Ĵöûéŕ~~]");
    }
}
