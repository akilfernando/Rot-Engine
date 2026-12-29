//! The tags a Text with Rich Text on reads: a small, closed set parsed here
//! into runs of text with one style each. Nothing from the text reaches the
//! drawing code as markup.
//!
//! - `<b>…</b>` bold and `<i>…</i>` italic.
//! - `<color=NAME>…</color>` or `<color=#rrggbb>`, `#rrggbbaa`, `#rgb`,
//!   `#rgba`. The value may be in double quotes.
//! - `<size=N%>…</size>`: N percent of the Text's size, 1 to 1000.
//! - `&lt;`, `&gt;` and `&amp;` write `<`, `>` and `&`. Any other `&` is
//!   itself.
//!
//! Tag names and colour names ignore case. Tags nest, at most
//! [`MAX_DEPTH`] deep, and each closes in the reverse order it opened. Any
//! other `<`, a tag left open and a closing tag that does not match are
//! mistakes: the Text then shows exactly as typed.
use std::borrow::Cow;

/// The deepest tags may nest.
pub const MAX_DEPTH: usize = 16;

/// One piece of a Text with a single style.
#[derive(Clone, Debug, PartialEq)]
pub struct UiRun {
    pub text: String,
    /// RGBA, each channel 0 to 1; none draws in the Text's colour.
    pub color: Option<[f32; 4]>,
    pub bold: bool,
    pub italic: bool,
    /// The share of the Text's font size, 1 for the size itself.
    pub size: f32,
}

/// Why a text's tags could not be read, and the character where it stopped,
/// counted from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiRichError {
    pub at: usize,
    pub reason: &'static str,
}

impl std::fmt::Display for UiRichError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} at character {}", self.reason, self.at)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tag {
    Bold,
    Italic,
    Color,
    Size,
}

impl Tag {
    /// The tag a name in any case stands for.
    fn named(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "b" => Self::Bold,
            "i" => Self::Italic,
            "color" => Self::Color,
            "size" => Self::Size,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Bold => "b",
            Self::Italic => "i",
            Self::Color => "color",
            Self::Size => "size",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    color: Option<[f32; 4]>,
    bold: bool,
    italic: bool,
    size: f32,
}

/// The runs of a text with Rich Text on, or why its tags are a mistake.
/// Runs with the same style next to each other are one run; empty ones are
/// left out.
pub fn parse(text: &str) -> Result<Vec<UiRun>, UiRichError> {
    let mut runs: Vec<UiRun> = Vec::new();
    let mut stack: Vec<(Tag, Style)> = Vec::new();
    let mut style = Style {
        color: None,
        bold: false,
        italic: false,
        size: 1.0,
    };
    let mut current = String::new();
    let flush = |runs: &mut Vec<UiRun>, current: &mut String, style: Style| {
        if current.is_empty() {
            return;
        }
        if let Some(last) = runs.last_mut().filter(|last| {
            last.color == style.color
                && last.bold == style.bold
                && last.italic == style.italic
                && last.size == style.size
        }) {
            last.text.push_str(current);
        } else {
            runs.push(UiRun {
                text: std::mem::take(current),
                color: style.color,
                bold: style.bold,
                italic: style.italic,
                size: style.size,
            });
        }
        current.clear();
    };
    let mut rest = text;
    let mut chars = 0usize;
    while let Some(c) = rest.chars().next() {
        let at = chars + 1;
        match c {
            '<' => {
                let Some(end) = rest.find('>') else {
                    return Err(UiRichError {
                        at,
                        reason: "a < that is not a tag; write &lt; for the character",
                    });
                };
                let inside = &rest[1..end];
                let (closing, body) = match inside.strip_prefix('/') {
                    Some(body) => (true, body),
                    None => (false, inside),
                };
                let (name, value) = match body.split_once('=') {
                    Some((name, value)) => (name, Some(value)),
                    None => (body, None),
                };
                let Some(tag) = Tag::named(name) else {
                    return Err(UiRichError {
                        at,
                        reason: "an unknown tag; write &lt; for the character",
                    });
                };
                flush(&mut runs, &mut current, style);
                if closing {
                    if value.is_some() {
                        return Err(UiRichError {
                            at,
                            reason: "a closing tag with a value",
                        });
                    }
                    match stack.pop() {
                        Some((open, before)) if open == tag => style = before,
                        _ => {
                            return Err(UiRichError {
                                at,
                                reason: "a closing tag that does not match the open one",
                            })
                        }
                    }
                } else {
                    if stack.len() == MAX_DEPTH {
                        return Err(UiRichError {
                            at,
                            reason: "tags nested more than 16 deep",
                        });
                    }
                    let before = style;
                    match (tag, value) {
                        (Tag::Bold, None) => style.bold = true,
                        (Tag::Italic, None) => style.italic = true,
                        (Tag::Color, Some(value)) => {
                            style.color = Some(color(unquote(value)).ok_or(UiRichError {
                                at,
                                reason: "a colour that is not a name or #rrggbb",
                            })?);
                        }
                        (Tag::Size, Some(value)) => {
                            style.size *= size(unquote(value)).ok_or(UiRichError {
                                at,
                                reason: "a size that is not 1% to 1000%",
                            })?;
                        }
                        _ => {
                            return Err(UiRichError {
                                at,
                                reason:
                                    "a tag with a value it does not take, or without one it needs",
                            })
                        }
                    }
                    stack.push((tag, before));
                }
                chars += rest[..=end].chars().count();
                rest = &rest[end + 1..];
            }
            '&' => {
                let (length, written) =
                    entity(rest).map_or((1, '&'), |(entity, c)| (entity.len(), c));
                current.push(written);
                chars += length;
                rest = &rest[length..];
            }
            c => {
                current.push(c);
                chars += 1;
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if let Some((open, _)) = stack.last() {
        return Err(UiRichError {
            at: chars + 1,
            reason: match open.name() {
                "b" => "a <b> that is never closed",
                "i" => "an <i> that is never closed",
                "color" => "a <color> that is never closed",
                _ => "a <size> that is never closed",
            },
        });
    }
    flush(&mut runs, &mut current, style);
    Ok(runs)
}

/// The escape that starts `text`, and the character it writes.
fn entity(text: &str) -> Option<(&'static str, char)> {
    [("&lt;", '<'), ("&gt;", '>'), ("&amp;", '&')]
        .into_iter()
        .find(|(entity, _)| {
            text.get(..entity.len())
                .is_some_and(|start| start.eq_ignore_ascii_case(entity))
        })
}

/// The length in bytes of the markup `text` starts with, if any: an escape
/// such as `&lt;`, or a tag of a name this parser reads, through its `>`, or
/// through the end of `text` when it has none (a place in a string can split
/// a tag such as `<color={c}>`). Text that only rewrites letters skips these.
pub fn markup_len(text: &str) -> Option<usize> {
    if let Some((entity, _)) = entity(text) {
        return Some(entity.len());
    }
    let inside = text.strip_prefix('<')?;
    let inside = inside.strip_prefix('/').unwrap_or(inside);
    let name_end = inside.find(['=', '>']).unwrap_or(inside.len());
    Tag::named(&inside[..name_end])?;
    Some(text.find('>').map_or(text.len(), |end| end + 1))
}

/// Text as a Rich Text draws it as typed: `&` and `<` written as `&amp;`
/// and `&lt;`. Borrowed when there is neither.
pub fn escape(text: &str) -> Cow<'_, str> {
    if !text.contains(['<', '&']) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '&' => out.push_str("&amp;"),
            c => out.push(c),
        }
    }
    Cow::Owned(out)
}

fn unquote(value: &str) -> &str {
    value
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(value)
}

fn size(value: &str) -> Option<f32> {
    let percent: f32 = value.strip_suffix('%')?.parse().ok()?;
    (1.0..=1000.0).contains(&percent).then_some(percent / 100.0)
}

/// The colours a tag may name, as Unity's rich text names them.
const NAMED: &[(&str, u32)] = &[
    ("aqua", 0x00ffff),
    ("black", 0x000000),
    ("blue", 0x0000ff),
    ("brown", 0xa52a2a),
    ("cyan", 0x00ffff),
    ("darkblue", 0x0000a0),
    ("fuchsia", 0xff00ff),
    ("gray", 0x808080),
    ("green", 0x008000),
    ("grey", 0x808080),
    ("lightblue", 0xadd8e6),
    ("lime", 0x00ff00),
    ("magenta", 0xff00ff),
    ("maroon", 0x800000),
    ("navy", 0x000080),
    ("olive", 0x808000),
    ("orange", 0xffa500),
    ("purple", 0x800080),
    ("red", 0xff0000),
    ("silver", 0xc0c0c0),
    ("teal", 0x008080),
    ("white", 0xffffff),
    ("yellow", 0xffff00),
];

/// The names a colour tag accepts, in alphabetical order.
pub fn color_names() -> impl Iterator<Item = &'static str> {
    NAMED.iter().map(|(name, _)| *name)
}

fn color(value: &str) -> Option<[f32; 4]> {
    let channel = |byte: u32| byte as f32 / 255.0;
    if let Some(hex) = value.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let digits: Vec<u32> = hex.chars().filter_map(|c| c.to_digit(16)).collect();
        let pairs = |count: usize| -> [f32; 4] {
            let mut out = [1.0; 4];
            for (index, slot) in out.iter_mut().enumerate().take(count) {
                *slot = channel(digits[index * 2] * 16 + digits[index * 2 + 1]);
            }
            out
        };
        let singles = |count: usize| -> [f32; 4] {
            let mut out = [1.0; 4];
            for (index, slot) in out.iter_mut().enumerate().take(count) {
                *slot = channel(digits[index] * 17);
            }
            out
        };
        return match digits.len() {
            3 => Some(singles(3)),
            4 => Some(singles(4)),
            6 => Some(pairs(3)),
            8 => Some(pairs(4)),
            _ => None,
        };
    }
    let lower = value.to_ascii_lowercase();
    NAMED
        .iter()
        .find(|(name, _)| *name == lower)
        .map(|(_, rgb)| {
            [
                channel(rgb >> 16 & 0xff),
                channel(rgb >> 8 & 0xff),
                channel(rgb & 0xff),
                1.0,
            ]
        })
}

#[cfg(test)]
#[path = "game_ui_rich_tests.rs"]
mod tests;
