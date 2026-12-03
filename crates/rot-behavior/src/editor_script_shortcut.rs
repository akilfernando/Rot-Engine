//! `shortcut = "Ctrl+Shift+G"` in an editor script: the keys that run it.
//! The text uses the notation of the editor's Keyboard Shortcuts page:
//! modifiers in the order Ctrl, Alt, Shift, then one key, joined by `+`.
//! The editor only reads modifiers it can see on every desktop (Ctrl, Alt
//! and Shift), so a shortcut needs Ctrl or Alt; Shift alone or a bare key
//! would take keys the creator types or uses to move around.
use std::fmt;

/// Most bytes in a shortcut's text, as written in the file.
const MAX_SHORTCUT_BYTES: usize = 64;

/// The keys a shortcut may use, by their name on the Keyboard Shortcuts
/// page. Arrows, Escape and Minus are left out: the page shows them as
/// symbols a script could not easily type, and Escape cancels.
#[rustfmt::skip]
const KEYS: [&str; 70] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "F1", "F2",
    "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15", "F16",
    "F17", "F18", "F19", "F20", "Space", "Enter", "Tab", "Backspace", "Delete", "Insert", "Home",
    "End", "PageUp", "PageDown", ",", ".", "=", ";",
];
/// Keys written as themselves, which `+`-splitting cannot confuse.
const SYMBOL_KEYS: [&str; 5] = ["/", "\\", "[", "]", "`"];

/// A parsed shortcut. `key` is the canonical key name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditorScriptShortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: &'static str,
}

impl EditorScriptShortcut {
    /// Every key name a shortcut may end in.
    pub fn keys() -> impl Iterator<Item = &'static str> {
        KEYS.into_iter().chain(SYMBOL_KEYS)
    }

    /// Read a shortcut such as `"Ctrl+Shift+G"`. Modifiers may come in any
    /// order and case; [`fmt::Display`] writes the canonical text.
    pub fn parse(text: &str) -> Result<Self, String> {
        let invalid = || {
            format!(
                "shortcut needs Ctrl or Alt, optionally Shift, and one key, such as \"Ctrl+Alt+G\" (got {})",
                quoted(text)
            )
        };
        if text.len() > MAX_SHORTCUT_BYTES {
            return Err(invalid());
        }
        let mut parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let key_text = parts.pop().unwrap_or_default();
        let mut shortcut = Self {
            ctrl: false,
            alt: false,
            shift: false,
            key: "",
        };
        for part in parts {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut shortcut.ctrl,
                "alt" => &mut shortcut.alt,
                "shift" => &mut shortcut.shift,
                _ => return Err(invalid()),
            };
            if *flag {
                return Err(invalid());
            }
            *flag = true;
        }
        shortcut.key = Self::keys()
            .find(|name| name.eq_ignore_ascii_case(key_text))
            .ok_or_else(invalid)?;
        if !shortcut.ctrl && !shortcut.alt {
            return Err(invalid());
        }
        Ok(shortcut)
    }
}

impl fmt::Display for EditorScriptShortcut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}{}{}{}",
            if self.ctrl { "Ctrl+" } else { "" },
            if self.alt { "Alt+" } else { "" },
            if self.shift { "Shift+" } else { "" },
            self.key
        )
    }
}

/// A short, printable form of what the file wrote, for the warning.
fn quoted(text: &str) -> String {
    if text.len() <= MAX_SHORTCUT_BYTES && !text.chars().any(char::is_control) {
        format!("\"{text}\"")
    } else {
        "a text that is too long".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<String, String> {
        EditorScriptShortcut::parse(text).map(|shortcut| shortcut.to_string())
    }

    #[test]
    fn accepted_forms_read_back_as_the_shortcuts_page_writes_them() {
        for (written, canonical) in [
            ("Ctrl+Shift+G", "Ctrl+Shift+G"),
            ("shift+ctrl+g", "Ctrl+Shift+G"),
            ("Control+Alt+S", "Ctrl+Alt+S"),
            ("Alt+Shift+Ctrl+F7", "Ctrl+Alt+Shift+F7"),
            ("Alt+1", "Alt+1"),
            (" Ctrl + pageup ", "Ctrl+PageUp"),
            ("Ctrl+.", "Ctrl+."),
            ("Ctrl+/", "Ctrl+/"),
            ("Ctrl+Space", "Ctrl+Space"),
        ] {
            assert_eq!(parse(written).as_deref(), Ok(canonical), "{written}");
            // The canonical text reads back to itself.
            assert_eq!(parse(canonical).as_deref(), Ok(canonical));
        }
    }

    #[test]
    fn bare_keys_shift_alone_and_unknown_parts_are_refused() {
        for text in [
            "",
            "G",
            "F5",
            "Shift+G",
            "Ctrl",
            "Ctrl+",
            "Ctrl+Shift",
            "Ctrl+Ctrl+G",
            "Super+G",
            "Cmd+G",
            "Ctrl+Up",
            "Ctrl+Escape",
            "Ctrl+GG",
            "Ctrl+G+H",
            "Ctrl+F21",
            "Ctrl+-",
        ] {
            let error = parse(text).unwrap_err();
            assert!(error.contains("needs Ctrl or Alt"), "{text}: {error}");
        }
        let long = format!("Ctrl+{}", "A".repeat(80));
        let error = parse(&long).unwrap_err();
        assert!(error.contains("too long"), "{error}");
    }
}
