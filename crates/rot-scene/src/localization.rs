//! The project's string table: `strings.csv` at the project root, a `key`
//! column and one column per language. The file is untrusted input, so every
//! size is bounded and no byte sequence panics.
use crate::game_ui::{MAX_UI_KEY_BYTES, MAX_UI_TEXT_BYTES};
use std::collections::BTreeMap;

/// The file name at the project root and at the build root.
pub const STRINGS_FILE: &str = "strings.csv";
pub const MAX_LANGUAGES: usize = 64;
pub const MAX_KEYS: usize = 4096;
pub const MAX_LANGUAGE_BYTES: usize = 32;
pub const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;

/// Languages in column order, and for each key one string per language. An
/// empty string means the language has no string for the key.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StringTable {
    pub languages: Vec<String>,
    pub rows: BTreeMap<String, Vec<String>>,
}

impl StringTable {
    /// The non-empty strings of one language column.
    pub fn strings_for(&self, column: usize) -> BTreeMap<String, String> {
        self.rows
            .iter()
            .filter_map(|(key, cells)| {
                cells
                    .get(column)
                    .filter(|text| !text.is_empty())
                    .map(|text| (key.clone(), text.clone()))
            })
            .collect()
    }

    /// Read a table from the bytes of a file, checking the size and UTF-8.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(too_large());
        }
        let text = std::str::from_utf8(bytes)
            .map_err(|error| format!("{STRINGS_FILE} is not UTF-8 text: {error}"))?;
        Self::parse(text)
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_FILE_BYTES {
            return Err(too_large());
        }
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut reader = Reader {
            chars: text.chars().peekable(),
            line: 1,
        };
        let mut table = Self::default();
        let mut header = false;
        while let Some((line, cells)) = reader.record()? {
            if cells.len() == 1 && cells[0].is_empty() {
                continue;
            }
            if header {
                table.read_row(line, cells)?;
            } else {
                table.read_header(line, cells)?;
                header = true;
            }
        }
        if !header {
            return Err(format!("{STRINGS_FILE} is empty; it needs a header row"));
        }
        Ok(table)
    }

    fn read_header(&mut self, line: usize, cells: Vec<String>) -> Result<(), String> {
        if cells[0].trim() != "key" {
            return Err(format!(
                "{STRINGS_FILE} line {line}: the first column must be named key"
            ));
        }
        if cells.len() == 1 {
            return Err(format!(
                "{STRINGS_FILE} line {line}: add a column for at least one language"
            ));
        }
        if cells.len() - 1 > MAX_LANGUAGES {
            return Err(format!(
                "{STRINGS_FILE} line {line}: at most {MAX_LANGUAGES} languages"
            ));
        }
        for name in cells.into_iter().skip(1) {
            let name = name.trim().to_owned();
            if name.is_empty() || name.len() > MAX_LANGUAGE_BYTES {
                return Err(format!(
                    "{STRINGS_FILE} line {line}: a language name must be 1 to {MAX_LANGUAGE_BYTES} bytes"
                ));
            }
            if self.languages.contains(&name) {
                return Err(format!(
                    "{STRINGS_FILE} line {line}: language {name:?} appears twice"
                ));
            }
            self.languages.push(name);
        }
        Ok(())
    }

    fn read_row(&mut self, line: usize, mut cells: Vec<String>) -> Result<(), String> {
        let width = self.languages.len();
        if cells.len() > width + 1 {
            return Err(format!(
                "{STRINGS_FILE} line {line}: {} cells but the header has {}",
                cells.len(),
                width + 1
            ));
        }
        cells.resize(width + 1, String::new());
        let key = cells.remove(0);
        if key.is_empty() || key.len() > MAX_UI_KEY_BYTES {
            return Err(format!(
                "{STRINGS_FILE} line {line}: a key must be 1 to {MAX_UI_KEY_BYTES} bytes"
            ));
        }
        if let Some(cell) = cells
            .iter()
            .find(|cell| cell.len() > MAX_UI_TEXT_BYTES || cell.contains('\0'))
        {
            let reason = if cell.contains('\0') {
                "contains a NUL byte"
            } else {
                "is longer than a Text allows"
            };
            return Err(format!(
                "{STRINGS_FILE} line {line}: a string for {key:?} {reason}"
            ));
        }
        if self.rows.len() >= MAX_KEYS {
            return Err(format!(
                "{STRINGS_FILE} line {line}: at most {MAX_KEYS} keys"
            ));
        }
        if self.rows.insert(key.clone(), cells).is_some() {
            return Err(format!(
                "{STRINGS_FILE} line {line}: key {key:?} appears twice"
            ));
        }
        Ok(())
    }

    /// The table as CSV with LF line ends; cells are quoted only when needed.
    pub fn to_csv(&self) -> String {
        let mut out = String::from("key");
        for language in &self.languages {
            out.push(',');
            push_cell(&mut out, language);
        }
        out.push('\n');
        for (key, cells) in &self.rows {
            push_cell(&mut out, key);
            for column in 0..self.languages.len() {
                out.push(',');
                push_cell(&mut out, cells.get(column).map_or("", String::as_str));
            }
            out.push('\n');
        }
        out
    }
}

fn too_large() -> String {
    format!(
        "{STRINGS_FILE} is larger than {} MiB",
        MAX_FILE_BYTES / (1024 * 1024)
    )
}

fn push_cell(out: &mut String, cell: &str) {
    if cell.contains([',', '"', '\n', '\r']) || cell.starts_with(' ') || cell.ends_with(' ') {
        out.push('"');
        out.push_str(&cell.replace('"', "\"\""));
        out.push('"');
    } else {
        out.push_str(cell);
    }
}

struct Reader<'a> {
    chars: std::iter::Peekable<std::str::Chars<'a>>,
    line: usize,
}

impl Reader<'_> {
    /// The next record and the line it starts on, or `None` at the end.
    fn record(&mut self) -> Result<Option<(usize, Vec<String>)>, String> {
        if self.chars.peek().is_none() {
            return Ok(None);
        }
        let start = self.line;
        let mut cells = Vec::new();
        loop {
            let (cell, comma) = self.cell(start)?;
            cells.push(cell);
            if !comma {
                return Ok(Some((start, cells)));
            }
        }
    }

    /// One cell and whether a comma ended it (else a line end or the end of
    /// the text did).
    fn cell(&mut self, start: usize) -> Result<(String, bool), String> {
        let mut cell = String::new();
        if self.chars.peek() == Some(&'"') {
            self.chars.next();
            loop {
                match self.chars.next() {
                    None => {
                        return Err(format!(
                            "{STRINGS_FILE} line {start}: a quoted cell is never closed"
                        ))
                    }
                    Some('"') if self.chars.peek() == Some(&'"') => {
                        self.chars.next();
                        cell.push('"');
                    }
                    Some('"') => break,
                    Some(c) => {
                        if c == '\n' {
                            self.line += 1;
                        }
                        cell.push(c);
                    }
                }
            }
            if !matches!(self.chars.peek(), None | Some(',' | '\n' | '\r')) {
                return Err(format!(
                    "{STRINGS_FILE} line {start}: text after a closing quote"
                ));
            }
        } else {
            while let Some(&c) = self.chars.peek() {
                if matches!(c, ',' | '\n' | '\r') {
                    break;
                }
                cell.push(c);
                self.chars.next();
            }
        }
        let comma = match self.chars.next() {
            Some(',') => true,
            Some('\r') => {
                if self.chars.peek() == Some(&'\n') {
                    self.chars.next();
                }
                self.line += 1;
                false
            }
            Some('\n') => {
                self.line += 1;
                false
            }
            _ => false,
        };
        Ok((cell, comma))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> StringTable {
        StringTable::parse(text).unwrap()
    }

    #[test]
    fn plain_table_keeps_column_order() {
        let table = ok("key,English,Français\nplay,Play,Jouer\nquit,Quit,Quitter\n");
        assert_eq!(table.languages, ["English", "Français"]);
        assert_eq!(table.rows["quit"], ["Quit", "Quitter"]);
        assert_eq!(table.strings_for(1)["play"], "Jouer");
    }

    #[test]
    fn quoted_cells_hold_commas_quotes_and_line_breaks() {
        let table = ok("key,en\r\na,\"x, \"\"y\"\"\r\nz\"\r\nb,plain");
        assert_eq!(table.rows["a"], ["x, \"y\"\r\nz"]);
        assert_eq!(table.rows["b"], ["plain"]);
    }

    #[test]
    fn crlf_lf_bom_and_blank_lines() {
        let table = ok("\u{feff}key,en\r\n\r\na,A\n\nb,B\r\n");
        assert_eq!(table.rows.len(), 2);
        assert_eq!(table.languages, ["en"]);
    }

    #[test]
    fn empty_cell_means_no_string() {
        let table = ok("key,en,fr\na,A,\nb,,B\n");
        assert!(!table.strings_for(1).contains_key("a"));
        assert!(!table.strings_for(0).contains_key("b"));
    }

    #[test]
    fn round_trip() {
        let table =
            ok("key,en,fr\na,\"1, 2\",\"say \"\"hi\"\"\"\nb,,\" pad \"\nc,\"two\nlines\",x\n");
        assert_eq!(ok(&table.to_csv()), table);
    }

    #[test]
    fn short_row_pads_and_long_row_errors() {
        let table = ok("key,en,fr\na,A\n");
        assert_eq!(table.rows["a"], ["A", ""]);
        let error = StringTable::parse("key,en\na,A\nb,B,C\n").unwrap_err();
        assert!(error.contains("line 3"), "{error}");
    }

    #[test]
    fn duplicate_key_and_language_error_with_the_line() {
        let error = StringTable::parse("key,en\na,A\nb,B\na,C\n").unwrap_err();
        assert!(
            error.contains("line 4") && error.contains("twice"),
            "{error}"
        );
        assert!(StringTable::parse("key,en,en\n")
            .unwrap_err()
            .contains("twice"));
    }

    #[test]
    fn header_rules() {
        assert!(StringTable::parse("").unwrap_err().contains("empty"));
        assert!(StringTable::parse("id,en\n").unwrap_err().contains("key"));
        assert!(StringTable::parse("key\n")
            .unwrap_err()
            .contains("language"));
        assert!(StringTable::parse("key,\n")
            .unwrap_err()
            .contains("language name"));
    }

    #[test]
    fn unclosed_quote_and_text_after_quote_error() {
        let error = StringTable::parse("key,en\na,\"open\nb,B\n").unwrap_err();
        assert!(
            error.contains("line 2") && error.contains("never closed"),
            "{error}"
        );
        assert!(StringTable::parse("key,en\na,\"x\"y\n")
            .unwrap_err()
            .contains("after a closing quote"));
    }

    #[test]
    fn every_limit_is_enforced() {
        let languages = (0..=MAX_LANGUAGES)
            .map(|n| format!("l{n}"))
            .collect::<Vec<_>>();
        assert!(StringTable::parse(&format!("key,{}\n", languages.join(","))).is_err());
        assert_eq!(
            ok(&format!("key,{}\n", languages[..MAX_LANGUAGES].join(",")))
                .languages
                .len(),
            MAX_LANGUAGES
        );
        let long_name = "x".repeat(MAX_LANGUAGE_BYTES + 1);
        assert!(StringTable::parse(&format!("key,{long_name}\n")).is_err());
        let long_key = "k".repeat(MAX_UI_KEY_BYTES + 1);
        assert!(StringTable::parse(&format!("key,en\n{long_key},A\n")).is_err());
        assert!(StringTable::parse("key,en\n,A\n").is_err());
        let long_text = "t".repeat(MAX_UI_TEXT_BYTES + 1);
        assert!(StringTable::parse(&format!("key,en\na,{long_text}\n")).is_err());
        let fit_text = "t".repeat(MAX_UI_TEXT_BYTES);
        assert_eq!(ok(&format!("key,en\na,{fit_text}\n")).rows.len(), 1);
        assert!(StringTable::parse("key,en\na,\"x\0y\"\n")
            .unwrap_err()
            .contains("NUL"));
        let rows = |count: usize| (0..count).map(|n| format!("k{n},v\n")).collect::<String>();
        assert!(
            StringTable::parse(&format!("key,en\n{}", rows(MAX_KEYS + 1)))
                .unwrap_err()
                .contains("4096")
        );
        assert_eq!(
            ok(&format!("key,en\n{}", rows(MAX_KEYS))).rows.len(),
            MAX_KEYS
        );
        assert!(StringTable::parse_bytes(&vec![b'a'; MAX_FILE_BYTES + 1])
            .unwrap_err()
            .contains("MiB"));
    }

    #[test]
    fn bad_bytes_error_without_panicking() {
        assert!(StringTable::parse_bytes(b"key,en\na,\xff\xfe\n")
            .unwrap_err()
            .contains("UTF-8"));
        for junk in [
            "\"",
            ",,,",
            "\r",
            "key,en\n\"\"\"",
            "key,\"",
            "\u{feff}",
            "key,en\na,\r",
        ] {
            let _ = StringTable::parse(junk);
        }
    }
}
