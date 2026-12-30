//! `{action:jump}` in a Text: the place shows what the player presses for
//! that Input Action on the device in use. It is filled when the Text is
//! drawn or measured, so a prompt follows the player with no script.
//! Exactly `{action:` + an action ID + `}` is a place; everything else is
//! drawn as typed. `\{action:jump\}` writes the place itself.
use std::borrow::Cow;

use super::{rich, MAX_UI_TEXT_BYTES};
use crate::input::ActionPrompts;
use crate::localization::direction::{has_right_to_left, isolated};

const OPEN: &str = "{action:";

/// The action ID of the place that `text` starts with, and the place's
/// length in bytes.
pub fn action_place(text: &str) -> Option<(&str, usize)> {
    let rest = text.strip_prefix(OPEN)?;
    let id = &rest[..rest.find('}')?];
    crate::validate_id(id).ok()?;
    Some((id, OPEN.len() + id.len() + 1))
}

/// A place written to be shown as it is, `\{action:jump\}`, that `text`
/// starts with: the action ID and the whole length. The second backslash
/// may be left out.
fn literal_place(text: &str) -> Option<(&str, usize)> {
    let place = text.strip_prefix('\\')?;
    if let Some((id, length)) = action_place(place) {
        // An ID holds no backslash, so this is the short form.
        return Some((id, 1 + length));
    }
    let rest = place.strip_prefix(OPEN)?;
    let id = &rest[..rest.find("\\}")?];
    crate::validate_id(id).ok()?;
    Some((id, 1 + OPEN.len() + id.len() + 2))
}

/// The action IDs a text's places name, in order.
pub fn actions(text: &str) -> impl Iterator<Item = &str> {
    let mut at = 0;
    std::iter::from_fn(move || loop {
        let open = at + text[at..].find(OPEN)?;
        at = open + OPEN.len();
        if text[..open].ends_with('\\') {
            continue;
        }
        if let Some((id, _)) = action_place(&text[open..]) {
            return Some(id);
        }
    })
}

/// What a place shows: the action's prompt, with its brackets kept from
/// being tags on a Rich Text, or `None` to leave the place as written.
pub(crate) fn shown<'a>(
    prompts: &'a ActionPrompts,
    action: &str,
    rich_text: bool,
) -> Option<Cow<'a, str>> {
    let prompt = prompts.get(action)?;
    Some(if rich_text {
        rich::escape(prompt)
    } else {
        Cow::Borrowed(prompt)
    })
}

/// Whether a text can hold a place at all.
pub fn has_place(text: &str) -> bool {
    text.contains(OPEN)
}

/// Fill a text's places. A place whose action is unknown or has no source
/// stays as written.
pub(crate) fn fill<'a>(text: &'a str, prompts: &ActionPrompts, rich_text: bool) -> Cow<'a, str> {
    if !has_place(text) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    // Among right-to-left words a prompt such as `Ctrl+E` keeps its order.
    let mixed = has_right_to_left(text);
    let mut rest = text;
    while let Some(at) = rest.find(['{', '\\']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some((id, length)) = action_place(rest) {
            match shown(prompts, id, rich_text) {
                Some(prompt) if mixed => out.push_str(&isolated(&prompt)),
                Some(prompt) => out.push_str(&prompt),
                None => out.push_str(&rest[..length]),
            }
            rest = &rest[length..];
        } else if let Some((id, length)) = literal_place(rest) {
            out.push_str(OPEN);
            out.push_str(id);
            out.push('}');
            rest = &rest[length..];
        } else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    // A translation can be longer than its place; a Text has one limit.
    let mut end = MAX_UI_TEXT_BYTES.min(out.len());
    while !out.is_char_boundary(end) {
        end -= 1;
    }
    out.truncate(end);
    Cow::Owned(out)
}

#[cfg(test)]
#[path = "game_ui_prompt_tests.rs"]
mod tests;
